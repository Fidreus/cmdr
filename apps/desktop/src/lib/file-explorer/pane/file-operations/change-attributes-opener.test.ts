/**
 * The Change attributes opener: it reads the press's paths once for the confirm, hands the dialog
 * a read over the same press, and answers the one pane with no listing to read in an alert.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest'

const mocks = vi.hoisted(() => ({
  blocked: false,
  hasBackendListing: true,
  pressed: {
    kind: 'read',
    value: { paths: ['/d/a.txt', '/d/sub'], fileCount: 1, folderCount: 1 },
    onSelection: true,
  } as
    | { kind: 'read'; value: { paths: string[]; fileCount: number; folderCount: number }; onSelection: boolean }
    | { kind: 'none' },
}))
vi.mock('./operation-start-gate', () => ({ operationStartIsBlocked: () => mocks.blocked }))
vi.mock('../volume/volume-capabilities', () => ({
  capabilitiesForPane: () => ({ hasBackendListing: mocks.hasBackendListing }),
}))
vi.mock('../listing/pressed-rows', () => ({ readPressedRows: () => Promise.resolve(mocks.pressed) }))
vi.mock('#lib/tauri-commands/index.js', () => ({ getDeleteSelection: vi.fn() }))
vi.mock('#lib/file-operations/attributes/overview-read.js', () => ({ overviewReadForPress: () => 'the-read' }))

import { openChangeAttributesDialog } from './change-attributes-opener'
import type { PaneAccess } from '../pane-access'

function rig() {
  const dialogs = { showAlert: vi.fn(), showChangeAttributes: vi.fn() }
  const access = {
    getFocusedPane: () => 'left',
    getPaneRef: () => ({ getListingId: () => 'listing-1' }),
    getPaneVolumeId: () => 'root',
    getPanePath: () => '/d',
    getShowHiddenFiles: () => false,
  } as unknown as PaneAccess
  return { dialogs, access }
}

beforeEach(() => {
  mocks.blocked = false
  mocks.hasBackendListing = true
})

describe('openChangeAttributesDialog', () => {
  it('opens on the press’s paths and counts, with a read over the same press', async () => {
    const { dialogs, access } = rig()

    await openChangeAttributesDialog(access, dialogs as never)

    expect(dialogs.showChangeAttributes).toHaveBeenCalledExactlyOnceWith({
      sourcePaneSide: 'left',
      read: 'the-read',
      sourcePaths: ['/d/a.txt', '/d/sub'],
      sourceFolderPath: '/d',
      sourceVolumeId: 'root',
      fileCount: 1,
      folderCount: 1,
      initiator: 'user',
    })
  })

  it('says why in an alert on a pane with no listing to read (the search results)', async () => {
    mocks.hasBackendListing = false
    const { dialogs, access } = rig()

    await openChangeAttributesDialog(access, dialogs as never)

    expect(dialogs.showAlert).toHaveBeenCalledOnce()
    expect(dialogs.showChangeAttributes).not.toHaveBeenCalled()
  })

  it('opens nothing while another operation dialog blocks a start', async () => {
    mocks.blocked = true
    const { dialogs, access } = rig()

    await openChangeAttributesDialog(access, dialogs as never)

    expect(dialogs.showChangeAttributes).not.toHaveBeenCalled()
  })
})
