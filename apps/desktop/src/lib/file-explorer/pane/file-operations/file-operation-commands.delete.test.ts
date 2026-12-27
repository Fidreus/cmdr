import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import type { FilePaneAPI } from '../types'
import type { DeleteDialogPropsData } from '../dialogs/dialog-props'
import { MAX_VISIBLE_ITEMS } from '#lib/file-operations/delete/delete-dialog-utils.js'

// The delete half of the `file-operation-commands` specs: F8 / ⇧F8 opening its confirmation. Stubs
// and fixtures live in `file-operation-commands.test-harness.ts`, shared with the other halves. Every factory below
// reaches the harness through a lazy `await import`, which is what lets the
// harness stay free of a `vi.hoisted` block.
vi.mock('#lib/tauri-commands/index.js', async () => {
  const { spies } = await import('./file-operation-commands.test-harness')
  const { asListingLookupError } = await vi.importActual<typeof import('#lib/tauri-commands/listing-gone.js')>(
    '#lib/tauri-commands/listing-gone.js',
  )
  return {
    DEFAULT_VOLUME_ID: 'root',
    asListingLookupError,
    getFileAt: spies.getFileAt,
    getDeleteSelection: spies.getDeleteSelection,
    trashRoutingForPaths: spies.trashRoutingForPaths,
    checkHomeFolderGuard: spies.checkHomeFolderGuard,
  }
})

vi.mock('#lib/ui/toast/index.js', async () => ({
  addToast: (await import('./file-operation-commands.test-harness')).spies.addToast,
}))

vi.mock('#lib/search/snapshot-store.svelte.js', async () => {
  const { spies, resolveSnapshotEntriesStub } = await import('./file-operation-commands.test-harness')
  return {
    getSnapshot: spies.getSnapshot,
    resolveSnapshotEntries: resolveSnapshotEntriesStub,
    // Pure namespace arithmetic with no store state behind it, so the mock keeps
    // the real shape rather than a spy.
    snapshotIdFromPanePath: (path: string) =>
      path.startsWith('search-results://') ? path.slice('search-results://'.length) : null,
  }
})

// Source/dest routing reads the capability table via `capabilitiesFor`, which
// resolves fsType/category from the volume store for real ids. The 'search-results'
// id short-circuits before the lookup; real ids ('root', …) fall to the listable
// `local` default with an empty store. The read-only alerts read `access.getVolumes()`
// (the test's own `volumes` fixture), NOT the store — those stay per-VolumeInfo.
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

vi.mock('#lib/search/capabilities.js', () => ({
  searchResultsNotAFolderToast: () => 'Search results aren’t a folder. Pick a real destination.',
}))

vi.mock('#lib/file-viewer/open-viewer.js', async () => ({
  openFileViewer: (await import('./file-operation-commands.test-harness')).spies.openFileViewer,
}))

vi.mock('#lib/file-operations/mkdir/new-folder-operations.js', async () => ({
  getInitialFolderName: (await import('./file-operation-commands.test-harness')).spies.getInitialFolderName,
}))

vi.mock('#lib/file-operations/mkfile/new-file-operations.js', async () => ({
  getInitialFileName: (await import('./file-operation-commands.test-harness')).spies.getInitialFileName,
}))

// Keep the pure helpers (`getDestinationVolumeInfo`, `buildTransferPropsFromSnapshot`)
// real so the read-only and snapshot assertions exercise the actual props builders;
// stub only the two listing-id-driven async builders, which would otherwise reach
// into un-mocked tauri-commands. This lets us assert which branch (selection vs
// cursor) ran without standing up a full listing fixture.
vi.mock('./transfer-operations', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./transfer-operations')>()
  const { spies } = await import('./file-operation-commands.test-harness')
  return {
    ...actual,
    buildTransferPropsFromSelection: spies.buildTransferPropsFromSelection,
    buildTransferPropsFromCursor: spies.buildTransferPropsFromCursor,
  }
})

vi.mock('#lib/logging/logger.js', async () => {
  const { spies } = await import('./file-operation-commands.test-harness')
  return { getAppLogger: () => ({ error: vi.fn(), warn: spies.logWarn, info: spies.logInfo, debug: spies.logDebug }) }
})

import { createFileOperationCommands } from './file-operation-commands'
import { createPendingPressKeys } from './pending-press-keys'
import {
  spies,
  buildAccess,
  buildDialogs,
  buildPaneRef,
  fileEntry,
  deleteSelectionOf,
  volume,
  type DialogsStub,
} from './file-operation-commands.test-harness'

const {
  getDeleteSelection: getDeleteSelectionSpy,
  trashRoutingForPaths: trashRoutingSpy,
  checkHomeFolderGuard: homeGuardSpy,
} = spies

function create(access: ReturnType<typeof buildAccess>, dialogs: DialogsStub) {
  return createFileOperationCommands(
    access,
    dialogs as unknown as Parameters<typeof createFileOperationCommands>[1],
    createPendingPressKeys(),
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  // `clearAllMocks` leaves implementations in place, so the routing answer is
  // re-stated here: an unset one would leak across tests in file order.
  trashRoutingSpy.mockResolvedValue({ routing: 'trash', folderMayHoldOnlineOnly: false })
  homeGuardSpy.mockResolvedValue(null)
})

describe('openDeleteDialog', () => {
  it('bails when the focused pane has no listing id', async () => {
    const access = buildAccess({ paneRefs: { left: buildPaneRef({ listingId: null }) }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
  })

  it('refuses on a read-only volume with the exact alert', async () => {
    const access = buildAccess({
      paneRefs: { left: buildPaneRef({ listingId: 'lst-1' }) },
      volumes: [volume({ mountIsReadOnly: true })],
    })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showAlert).toHaveBeenCalledWith(
      'Read-only volume',
      'This is a read-only volume. Deleting files isn’t possible here.',
    )
    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
  })

  it('opens a PERMANENT delete confirm inside a zip (no trash, archive flag)', async () => {
    // Deleting an entry inside a zip is permanent: there's no Trash inside an
    // archive. Even with the trash preselect (F8, `permanent: false`) and a
    // trash-capable parent drive, the confirm forces permanent, drops trash, and
    // sets the archive flag so the dialog shows the archive warning.
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([fileEntry({ name: 'inner.txt' })]))
    const access = buildAccess({
      paneRefs: { left: buildPaneRef({ listingId: 'lst-1', selectedIndices: [0] }) },
      volumes: [volume({ supportsTrash: true })],
      paths: { left: '/left/foo.zip/inner' },
    })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showAlert).not.toHaveBeenCalled()
    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: true,
      supportsTrash: false,
      isArchive: true,
      sourceFolderPath: '/left/foo.zip/inner',
    })
  })

  it('deletes the selection (hasSelection branch) and is not flagged as from-cursor', async () => {
    getDeleteSelectionSpy.mockResolvedValue(
      deleteSelectionOf([fileEntry({ name: 'a.txt' }), fileEntry({ name: 'b.txt' })]),
    )
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [1, 2], hasParent: true })
    const access = buildAccess({
      paneRefs: { left: paneRef },
      volumes: [volume()],
      paths: { left: '/left/dir' },
    })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: true, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation).toHaveBeenCalledTimes(1)
    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isFromCursor: false,
      isPermanent: true,
      sourceFolderPath: '/left/dir',
      sourceVolumeId: 'root',
    })
  })

  it('deletes the cursor item (no-selection branch) flagged as from-cursor', async () => {
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([fileEntry({ name: 'cur.txt' })]))
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [], cursorIndex: 3 })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({ isFromCursor: true })
  })

  it('looks up supportsTrash from the source volume', async () => {
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([fileEntry()]))
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [0] })
    const access = buildAccess({
      paneRefs: { left: paneRef },
      volumes: [volume({ supportsTrash: false })],
    })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({ supportsTrash: false })
  })

  it('bails when getDeleteSelection throws something other than a listing refusal', async () => {
    getDeleteSelectionSpy.mockRejectedValue(new Error('boom'))
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [0] })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
  })

  it('a press about one item reads the cursor row alone, whatever is selected', async () => {
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([fileEntry({ name: 'cur.txt', path: '/left/cur.txt' })]))
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [1, 2], cursorIndex: 4 })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user', cursorPath: '/left/cur.txt' })

    expect(getDeleteSelectionSpy.mock.calls[0][2]).toEqual([4])
    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      sourcePaths: ['/left/cur.txt'],
      isFromCursor: true,
    })
  })

  it('opens nothing when the cursor row is no longer the item the press named', async () => {
    getDeleteSelectionSpy.mockResolvedValue(
      deleteSelectionOf([fileEntry({ name: 'other.txt', path: '/left/other.txt' })]),
    )
    const paneRef = buildPaneRef({ listingId: 'lst-1', cursorIndex: 4 })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user', cursorPath: '/left/cur.txt' })

    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
  })

  it('bails when the read names no rows', async () => {
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([]))
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices: [0] })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()

    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
  })
})

/** #1965: F8 on a huge selection opens on a short preview plus counts, and the delete still acts on every
 *  selected row, exactly. */
describe('openDeleteDialog on a huge selection', () => {
  const SELECTED = 200_000
  const rows = Array.from({ length: SELECTED }, (_, i) =>
    fileEntry({ name: `f${String(i)}`, path: `/left/dir/f${String(i)}` }),
  )
  // Every other row of a 400k folder, so the read must carry the selection's own rows, not a range.
  const selectedIndices = Array.from({ length: SELECTED }, (_, i) => i * 2)

  it('reads exactly the selected rows with only the preview whole, and deletes every selected path in order', async () => {
    getDeleteSelectionSpy.mockImplementation((_listingId, _hidden, _indices, _sequence, previewLimit) =>
      Promise.resolve(deleteSelectionOf(rows, previewLimit)),
    )
    const paneRef = buildPaneRef({ listingId: 'lst-1', selectedIndices, hasParent: false })
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()
    await create(access, dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })
    const props = dialogs.showDeleteConfirmation.mock.calls[0][0] as DeleteDialogPropsData
    expect(getDeleteSelectionSpy).toHaveBeenCalledTimes(1)
    const [, , indices, , previewLimit] = getDeleteSelectionSpy.mock.calls[0]
    expect(indices).toEqual(selectedIndices)
    expect(previewLimit).toBe(MAX_VISIBLE_ITEMS)
    expect(props.items.preview).toHaveLength(MAX_VISIBLE_ITEMS)
    expect(props.items.preview.map((item) => item.name)).toEqual(rows.slice(0, MAX_VISIBLE_ITEMS).map((r) => r.name))
    expect(props.items).toMatchObject({ fileCount: SELECTED, folderCount: 0, symlinkCount: 0 })
    // Data safety: the confirm deletes `sourcePaths`, every selected row and nothing else.
    expect(props.sourcePaths).toHaveLength(SELECTED)
    expect(props.sourcePaths).toEqual(rows.map((r) => r.path))
    expect(props.itemSizes).toHaveLength(SELECTED)
  })
})

/** A watcher insert above the selection, landing between the pane applying its
 *  rows and F8: the old row numbers now name the neighbor (`moved-listing.test-fixtures.ts`). */
describe('openDeleteDialog when the rows moved under the press', () => {
  afterEach(() => {
    vi.useRealTimers()
  })

  async function pressDelete(options: { onSelection: boolean; catchesUp: boolean }) {
    const moved = await import('../listing/moved-listing.test-fixtures')
    const pane = moved.createMovedPane({ onSelection: options.onSelection })
    getDeleteSelectionSpy.mockImplementation(
      options.catchesUp ? moved.catchingUpAfterRefusal(pane, moved.deleteSelection) : moved.deleteSelection,
    )
    const paneRef = { ...buildPaneRef({ listingId: moved.MOVED_LISTING_ID }), ...pane } as unknown as FilePaneAPI
    const access = buildAccess({ paneRefs: { left: paneRef }, volumes: [volume()] })
    const dialogs = buildDialogs()
    await create(access, dialogs).openDeleteDialog({ permanent: true, initiator: 'user' })
    return { dialogs, moved }
  }

  it.each([true, false])(
    'waits for the pane to apply the diff and offers the file it picked (selection: %s)',
    async (onSelection) => {
      const { dialogs, moved } = await pressDelete({ onSelection, catchesUp: true })

      expect(dialogs.showDeleteConfirmation).toHaveBeenCalledTimes(1)
      expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({ sourcePaths: [moved.SELECTED_PATH] })
      expect(spies.addToast).not.toHaveBeenCalled()
    },
  )

  it('refuses with the toast once the rows never settle within the budget', async () => {
    vi.useFakeTimers()
    const pressed = pressDelete({ onSelection: true, catchesUp: false })
    await vi.advanceTimersByTimeAsync(3_500)
    const { dialogs } = await pressed

    expect(dialogs.showDeleteConfirmation).not.toHaveBeenCalled()
    expect(spies.addToast).toHaveBeenCalledWith(
      'The list here is still updating, so nothing started. Try again in a moment.',
      { level: 'info' },
    )
  })
})

/** Online-only content in a cloud-storage folder can't reach the Trash without
 *  being downloaded first, so F8 there runs the permanent delete instead. The
 *  backend decides (`cloud_trash.rs`); this is how the answer reaches the dialog. */
describe('openDeleteDialog in a cloud-storage folder', () => {
  const cloudEntry = (name: string) => fileEntry({ name, path: `/Users/x/Library/CloudStorage/Dropbox/Work/${name}` })

  function cloudAccess() {
    return buildAccess({
      paneRefs: { left: buildPaneRef({ listingId: 'lst-1', selectedIndices: [0, 1] }) },
      volumes: [volume({ supportsTrash: true })],
      paths: { left: '/Users/x/Library/CloudStorage/Dropbox/Work' },
    })
  }

  beforeEach(() => {
    getDeleteSelectionSpy.mockResolvedValue(deleteSelectionOf([cloudEntry('a.pkg'), cloudEntry('b.pkg')]))
  })

  it('turns F8 into the permanent delete, and says why', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'permanentDeleteAllOnlineOnly', folderMayHoldOnlineOnly: false })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(trashRoutingSpy).toHaveBeenCalledWith([
      '/Users/x/Library/CloudStorage/Dropbox/Work/a.pkg',
      '/Users/x/Library/CloudStorage/Dropbox/Work/b.pkg',
    ])
    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: true,
      supportsTrash: false,
      cloudOnlineOnly: 'all',
    })
  })

  /** Shift+F8 was already permanent, but the in-dialog switch back to trash would
   *  hit the same refusal, so the trash stays off here too. */
  it('keeps the trash switch away from a Shift+F8 dialog too', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'permanentDeleteAllOnlineOnly', folderMayHoldOnlineOnly: false })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: true, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: true,
      supportsTrash: false,
      cloudOnlineOnly: 'all',
    })
  })

  /** The banner's two wordings differ in what they can offer as a way out, so the
   *  routing variant has to reach the dialog rather than collapsing to a boolean. */
  it('tells the dialog when only part of the selection is online-only', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'permanentDeleteMixedOnlineOnly', folderMayHoldOnlineOnly: false })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: true,
      supportsTrash: false,
      cloudOnlineOnly: 'mixed',
    })
  })

  /** Nothing evicted anywhere in the selection: the backend says `trash` and
   *  nothing about the dialog changes. */
  it('leaves everything else on the trash', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'trash', folderMayHoldOnlineOnly: false })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: false,
      supportsTrash: true,
      cloudOnlineOnly: null,
    })
  })

  /** There's no further trash to move it to, so F8 in the trash asks about deleting for good. */
  it('asks about a permanent delete for items already in the trash', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'permanentDeleteAlreadyInTrash', folderMayHoldOnlineOnly: false })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: true,
      supportsTrash: false,
      alreadyInTrash: true,
      cloudOnlineOnly: null,
    })
  })

  /** A selected FOLDER can't carry the flag itself, so the backend says "not yet"
   *  and the dialog's own scan walk finishes the answer. The dialog needs to know
   *  to wait, so the flag has to reach it. */
  it('forwards the unfinished answer for a folder, so the dialog waits on its walk', async () => {
    trashRoutingSpy.mockResolvedValue({ routing: 'trash', folderMayHoldOnlineOnly: true })
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: false,
      supportsTrash: true,
      cloudOnlineOnly: null,
      cloudFolderMayHoldOnlineOnly: true,
    })
  })

  it('keeps the trash when the question itself fails', async () => {
    trashRoutingSpy.mockRejectedValue(new Error('IPC gone'))
    const dialogs = buildDialogs()

    await create(cloudAccess(), dialogs).openDeleteDialog({ permanent: false, initiator: 'user' })

    expect(dialogs.showDeleteConfirmation.mock.calls[0][0]).toMatchObject({
      isPermanent: false,
      supportsTrash: true,
      cloudOnlineOnly: null,
    })
  })
})
