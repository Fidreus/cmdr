/** Copy and cut: what a pane puts on the clipboard, and what it refuses, in whose words. */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import type { FilePaneAPI } from '../types'
import {
  addToastSpy,
  buildAccess,
  buildDialogs,
  buildPaneRef,
  copyPathsToClipboardSpy,
  createClipboardOperations,
  cutPathsToClipboardSpy,
  dialogsStub,
  failure,
  getLiveShortcutsSpy,
  getSelectionSnapshotSpy,
  getSnapshotSpy,
  logErrorSpy,
  readClipboardFilesSpy,
  resolveSnapshotPathsSpy,
} from './test-clipboard-operations-harness'

describe('clipboard refusals a person can act on', () => {
  it('names the file whose path other apps can’t read (Windows: long path, trailing dot, CON)', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/Users/test_user_1/dup.'])
    copyPathsToClipboardSpy.mockRejectedValue(await failure({ type: 'noPlainPath', path: '/Users/test_user_1/dup.' }))
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })

    await createClipboardOperations(
      buildAccess({ paneRef, volumeId: 'search-results' }),
      buildDialogs(),
    ).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith(
      expect.stringContaining('“dup.”'),
      expect.objectContaining({ level: 'warn', timeoutMs: 15_000 }),
    )
    // An expected refusal the toast explains isn't an error: no backtrace, no error-report line.
    expect(logErrorSpy).not.toHaveBeenCalled()
  })

  it('says another app holds the clipboard when a cut can’t reach it', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/a.txt'])
    cutPathsToClipboardSpy.mockRejectedValue(await failure({ type: 'busy' }))
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })

    await createClipboardOperations(
      buildAccess({ paneRef, volumeId: 'search-results' }),
      buildDialogs(),
    ).cutToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith(
      'Another app is holding the clipboard. Try again in a moment.',
      expect.objectContaining({
        level: 'warn',
      }),
    )
  })

  it('keeps a refusal the gates already explain to the log', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/a.txt'])
    copyPathsToClipboardSpy.mockRejectedValue(await failure({ type: 'nothingToCopy' }))
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })

    await createClipboardOperations(
      buildAccess({ paneRef, volumeId: 'search-results' }),
      buildDialogs(),
    ).copyToClipboard()

    expect(addToastSpy).not.toHaveBeenCalled()
    expect(logErrorSpy).toHaveBeenCalled()
  })
})

describe('copyToClipboard', () => {
  it('copies snapshot paths by value and toasts the pluralized count for a search-results pane', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/a.txt', '/b.txt'])
    copyPathsToClipboardSpy.mockResolvedValue(2)
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(copyPathsToClipboardSpy).toHaveBeenCalledWith(['/a.txt', '/b.txt'])
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
    expect(addToastSpy).toHaveBeenCalledWith('Copied 2 items.', expect.objectContaining({ level: 'info' }))
  })

  it('uses the singular noun when a single snapshot item is copied', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/only.txt'])
    copyPathsToClipboardSpy.mockResolvedValue(1)
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('Copied 1 item.', expect.objectContaining({ level: 'info' }))
  })

  it('copies a snapshot whose rows sit on an ordinary volume, so the refusal stays narrow', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/Volumes/Stick/a.txt'])
    getSnapshotSpy.mockReturnValue({ volumeId: 'stick' })
    copyPathsToClipboardSpy.mockResolvedValue(1)
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({
      paneRef,
      volumeId: 'search-results',
      volumes: [{ id: 'stick', name: 'Stick', path: '/Volumes/Stick' }],
    })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(copyPathsToClipboardSpy).toHaveBeenCalledWith(['/Volumes/Stick/a.txt'])
  })

  it('falls back to the listing-id path when a snapshot resolves to no paths', async () => {
    resolveSnapshotPathsSpy.mockReturnValue([])
    getSelectionSnapshotSpy.mockResolvedValue({ paths: [], fileCount: 0, folderCount: 0 })
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(getSelectionSnapshotSpy).toHaveBeenCalled()
    expect(copyPathsToClipboardSpy).not.toHaveBeenCalled()
  })

  it("copies the selection read under the revision guard, in backend rows, with the pane's settings", async () => {
    getSelectionSnapshotSpy.mockResolvedValue({ paths: ['/d/a', '/d/b'], fileCount: 2, folderCount: 0 })
    copyPathsToClipboardSpy.mockResolvedValue(2)
    const paneRef = buildPaneRef({ listingId: 'lst-9', hasParent: true, selectedIndices: [1, 2], cursorIndex: 4 })
    const access = buildAccess({ paneRef, volumeId: 'root', showHiddenFiles: false })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    // `..` is pane row 0, so pane rows 1 and 2 are backend rows 0 and 1.
    expect(getSelectionSnapshotSpy).toHaveBeenCalledWith('lst-9', false, [0, 1], 0)
    expect(copyPathsToClipboardSpy).toHaveBeenCalledWith(['/d/a', '/d/b'])
    expect(addToastSpy).toHaveBeenCalledWith('Copied 2 items.', expect.objectContaining({ level: 'info' }))
  })

  it('copies the cursor row when nothing is selected', async () => {
    getSelectionSnapshotSpy.mockResolvedValue({ paths: ['/d/cur'], fileCount: 1, folderCount: 0 })
    copyPathsToClipboardSpy.mockResolvedValue(1)
    const paneRef = buildPaneRef({ listingId: 'lst-9', hasParent: true, selectedIndices: [], cursorIndex: 4 })

    await createClipboardOperations(buildAccess({ paneRef }), buildDialogs()).copyToClipboard()

    expect(getSelectionSnapshotSpy).toHaveBeenCalledWith('lst-9', true, [3], 0)
  })

  it('puts nothing on the clipboard with the cursor on the `..` row', async () => {
    const paneRef = buildPaneRef({ listingId: 'lst-9', hasParent: true, selectedIndices: [], cursorIndex: 0 })

    await createClipboardOperations(buildAccess({ paneRef }), buildDialogs()).copyToClipboard()

    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
    expect(copyPathsToClipboardSpy).not.toHaveBeenCalled()
  })

  it('does nothing when the focused pane has no listing id', async () => {
    const access = buildAccess({ paneRef: buildPaneRef({ listingId: null }) })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
    expect(addToastSpy).not.toHaveBeenCalled()
  })

  it('refuses copy inside an archive (writable parent) and points at F5/F6', async () => {
    // The pane's volumeId is the writable parent drive; the archive-ness is in the
    // PATH. Without the archive check ⌘C would push unresolvable archive-inner
    // paths onto the OS clipboard.
    const access = buildAccess({ volumeId: 'root', path: '/x/foo.zip/inner' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of an archive, use F5 to copy or F6 to move.', {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
  })

  it('names only the copy key out of an archive once no key moves', async () => {
    getLiveShortcutsSpy.mockImplementation((commandId) => (commandId === 'file.copy' ? ['F5'] : []))
    const access = buildAccess({ volumeId: 'root', path: '/x/foo.zip/inner' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of an archive, use F5.', {
      level: 'info',
      id: 'clipboard-copy',
    })
  })

  it('names the commands out of an archive once no key copies', async () => {
    getLiveShortcutsSpy.mockImplementation((commandId) => (commandId === 'file.move' ? ['F6'] : []))
    const access = buildAccess({ volumeId: 'root', path: '/x/foo.zip/inner' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of an archive, use the Copy or Move command.', {
      level: 'info',
      id: 'clipboard-copy',
    })
  })

  it('refuses copy inside the virtual `.git` portal and points at F5/F6', async () => {
    // A snapshot entry is reconstructed from git history, so it has no path the
    // OS clipboard can carry. Same shape as the archive refusal, its own wording.
    const access = buildAccess({ volumeId: 'root', path: '/x/repo/.git/branches/main' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of a git snapshot, use F5 to copy or F6 to move.', {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
  })

  it("refuses copy inside a restic repo's snapshot view and points at F5", async () => {
    // A backed-up file lives in the repo's packs, with no path the OS clipboard
    // can carry. Moving out of a backup is refused, so the hint names F5 only.
    const access = buildAccess({ volumeId: 'root', path: '/x/backup/Browse snapshots/latest/Users' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of a backup, use F5.', {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
  })

  it('names the Copy command out of a backup once no key copies', async () => {
    getLiveShortcutsSpy.mockReturnValue([])
    const access = buildAccess({ volumeId: 'root', path: '/x/backup/Browse snapshots/latest/Users' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of a backup, use the Copy command.', {
      level: 'info',
      id: 'clipboard-copy',
    })
  })

  it('copies normally from a REAL folder under `.git`', async () => {
    // `.git/refs/heads` is an ordinary local directory, so ⌘C is not refused.
    getSelectionSnapshotSpy.mockResolvedValue({ paths: ['/x/repo/.git/refs/heads/main'], fileCount: 1, folderCount: 0 })
    copyPathsToClipboardSpy.mockResolvedValue(1)
    const access = buildAccess({ volumeId: 'root', path: '/x/repo/.git/refs/heads' })

    await createClipboardOperations(access, buildDialogs()).copyToClipboard()

    expect(copyPathsToClipboardSpy).toHaveBeenCalledWith(['/x/repo/.git/refs/heads/main'])
  })
})

describe('cutToClipboard', () => {
  it('cuts snapshot paths by value and toasts the move-ready wording', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/a.txt', '/b.txt'])
    cutPathsToClipboardSpy.mockResolvedValue(2)
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    await createClipboardOperations(access, buildDialogs()).cutToClipboard()

    expect(cutPathsToClipboardSpy).toHaveBeenCalledWith(['/a.txt', '/b.txt'])
    expect(addToastSpy).toHaveBeenCalledWith(
      '2 items ready to move. Paste to complete.',
      expect.objectContaining({ level: 'info' }),
    )
  })

  it('cuts via listing id on a regular pane and toasts the singular move-ready wording', async () => {
    getSelectionSnapshotSpy.mockResolvedValue({ paths: ['/d/a'], fileCount: 1, folderCount: 0 })
    cutPathsToClipboardSpy.mockResolvedValue(1)
    const access = buildAccess({ volumeId: 'root' })

    await createClipboardOperations(access, buildDialogs()).cutToClipboard()

    expect(cutPathsToClipboardSpy).toHaveBeenCalledWith(['/d/a'])
    expect(addToastSpy).toHaveBeenCalledWith(
      '1 item ready to move. Paste to complete.',
      expect.objectContaining({ level: 'info' }),
    )
  })

  it('refuses cut inside an archive and points at F5/F6', async () => {
    const access = buildAccess({ volumeId: 'root', path: '/x/foo.zip/inner' })

    await createClipboardOperations(access, buildDialogs()).cutToClipboard()

    expect(addToastSpy).toHaveBeenCalledWith('To copy files out of an archive, use F5 to copy or F6 to move.', {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
  })

  it.each([
    ['a tar', '/x/foo.tar/inner', 'only zip archives can be edited'],
    ['a disk image Cmdr opened', '/x/foo.dmg/inner', 'You can copy files from it'],
    ['the virtual `.git` portal', '/x/repo/.git/commits/abc1234', 'browse and copy from them, but not change them'],
  ])('says at once that nothing can be cut out of %s, and names no move key', async (_, path, why) => {
    await createClipboardOperations(buildAccess({ volumeId: 'root', path }), buildDialogs()).cutToClipboard()

    expect(addToastSpy).toHaveBeenCalledExactlyOnceWith(expect.stringContaining(why), {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(addToastSpy).not.toHaveBeenCalledWith(expect.stringContaining('F6'), expect.anything())
    expect(getSelectionSnapshotSpy).not.toHaveBeenCalled()
  })

  it('refuses a cut on a read-only volume at once, and still copies from it', async () => {
    const image = { id: 'image', name: 'Test image', path: '/Volumes/Test image', mountIsReadOnly: true }
    const access = buildAccess({ volumeId: 'image', path: '/Volumes/Test image', volumes: [image] })
    const ops = createClipboardOperations(access, buildDialogs())

    await ops.cutToClipboard()
    expect(addToastSpy).toHaveBeenCalledExactlyOnceWith(
      '“Test image” is read-only. You can copy files from it, but not move them out.',
      { level: 'info', id: 'clipboard-copy' },
    )
    expect(cutPathsToClipboardSpy).not.toHaveBeenCalled()

    await ops.copyToClipboard()
    expect(copyPathsToClipboardSpy).toHaveBeenCalledTimes(1)
  })

  it('refuses a cut of search results from a read-only volume', async () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/Volumes/Test image/a.txt'])
    getSnapshotSpy.mockReturnValue({ volumeId: 'image' })
    const image = { id: 'image', name: 'Test image', path: '/Volumes/Test image', mountIsReadOnly: true }
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-1' })
    const access = buildAccess({ paneRef, volumeId: 'search-results', volumes: [image] })

    await createClipboardOperations(access, buildDialogs()).cutToClipboard()

    expect(cutPathsToClipboardSpy).not.toHaveBeenCalled()
    expect(addToastSpy).toHaveBeenCalledWith(expect.stringContaining('not move them out'), expect.anything())
  })
})

/** A watcher insert above the selection, landing between the pane applying its
 *  rows and ⌘C / ⌘X: the old row numbers now name the neighbor (`moved-listing.test-fixtures.ts`). */
describe('copy and cut when the rows moved under the press', () => {
  /** Every path a clipboard write put on the pasteboard. */
  let written: string[]

  beforeEach(async () => {
    const moved = await import('../listing/moved-listing.test-fixtures')
    written = []
    const byValue = (paths: string[]) => {
      written.push(...paths)
      return Promise.resolve(paths.length)
    }
    copyPathsToClipboardSpy.mockImplementation(byValue)
    cutPathsToClipboardSpy.mockImplementation(byValue)
    getSelectionSnapshotSpy.mockImplementation(moved.selectionSnapshot)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  async function movedAccess(options: { onSelection: boolean; catchesUp: boolean }) {
    const moved = await import('../listing/moved-listing.test-fixtures')
    const pane = moved.createMovedPane({ onSelection: options.onSelection })
    getSelectionSnapshotSpy.mockImplementation(
      options.catchesUp ? moved.catchingUpAfterRefusal(pane, moved.selectionSnapshot) : moved.selectionSnapshot,
    )
    const paneRef = { ...buildPaneRef({ listingId: moved.MOVED_LISTING_ID }), ...pane } as unknown as FilePaneAPI
    return { access: buildAccess({ paneRef }), moved }
  }

  it.each([
    ['copyToClipboard', true],
    ['cutToClipboard', true],
    ['cutToClipboard', false],
  ] as const)(
    '%s waits for the pane to apply the diff and puts the file it picked on the clipboard (selection: %s)',
    async (command, onSelection) => {
      const { access, moved } = await movedAccess({ onSelection, catchesUp: true })

      await createClipboardOperations(access, buildDialogs())[command]()

      expect(written).toEqual([moved.SELECTED_PATH])
    },
  )

  it('refuses with the toast once the rows never settle within the budget', async () => {
    vi.useFakeTimers()
    const { access } = await movedAccess({ onSelection: true, catchesUp: false })

    const pressed = createClipboardOperations(access, buildDialogs()).cutToClipboard()
    await vi.advanceTimersByTimeAsync(3_500)
    await pressed

    expect(written).toEqual([])
    expect(addToastSpy).toHaveBeenCalledWith(
      'The list here is still updating, so nothing started. Try again in a moment.',
      { level: 'info' },
    )
  })
})

describe('getSnapshotClipboardPaths', () => {
  it('resolves snapshot paths for a search-results pane', () => {
    resolveSnapshotPathsSpy.mockReturnValue(['/a.txt'])
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-7', selectedIndices: [0], cursorIndex: 0 })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    const result = createClipboardOperations(access, buildDialogs()).getSnapshotClipboardPaths()

    expect(resolveSnapshotPathsSpy).toHaveBeenCalledWith('sr-7', [0], 0)
    expect(result).toEqual({ paths: ['/a.txt'], snapshotId: 'sr-7' })
  })

  it('returns null when the focused pane is not a search-results pane', () => {
    const access = buildAccess({ volumeId: 'root' })

    expect(createClipboardOperations(access, buildDialogs()).getSnapshotClipboardPaths()).toBeNull()
    expect(resolveSnapshotPathsSpy).not.toHaveBeenCalled()
  })

  it('returns null when a search-results pane resolves to no paths', () => {
    resolveSnapshotPathsSpy.mockReturnValue([])
    const paneRef = buildPaneRef({ currentPath: 'search-results://sr-7' })
    const access = buildAccess({ paneRef, volumeId: 'search-results' })

    expect(createClipboardOperations(access, buildDialogs()).getSnapshotClipboardPaths()).toBeNull()
  })
})

describe('a share list', () => {
  it('refuses a share list both ways: no paste lands there, no copy or cut leaves it', async () => {
    const ops = createClipboardOperations(buildAccess({ volumeId: 'network', path: 'smb://host' }), buildDialogs())

    await ops.pasteFromClipboard(false)
    await ops.copyToClipboard()
    await ops.cutToClipboard()

    expect(dialogsStub.showAlert.mock.calls[0]?.[0]).toBe('Open a share first')
    expect(readClipboardFilesSpy).not.toHaveBeenCalled()
    expect(addToastSpy).toHaveBeenCalledWith(expect.stringContaining('A share is a place'), {
      level: 'info',
      id: 'clipboard-copy',
    })
    expect(copyPathsToClipboardSpy).not.toHaveBeenCalled()
    expect(cutPathsToClipboardSpy).not.toHaveBeenCalled()
  })
})
