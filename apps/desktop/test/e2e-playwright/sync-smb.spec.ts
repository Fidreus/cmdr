/**
 * E2E for Synchronize folders (⌥⇧F5) into a folder with no Trash: a Mirror → from a local folder onto the
 * SMB Docker fixture's guest share. A network share has no OS Trash, so the review groups the delete under
 * "Delete for good on the right" with its reason, and the run really deletes the file. Which side has a Trash
 * is the backend's (`apps/desktop/src-tauri/src/sync/facts.rs`, `has_os_trash`).
 *
 * **Linux Docker lane only**, like `smb.spec.ts`'s mounting specs: on macOS mounting the share needs an
 * OS-level permission dialog headless E2E can't approve. On Linux the share is a GVFS mount
 * (`e2e-shared/smb-fixtures.ts`), written through its `e2e-playwright/` suite folder.
 *
 * Shared steps: `sync-helpers.ts`. Requires `--features playwright-e2e,smb-e2e` and the SMB containers.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import {
  setupSmb,
  teardownSmb,
  guestMountPoint,
  requireGuestSuite,
  smbGuestCommands,
  smbWriteFile,
  SMB_E2E_SUITE_DIR,
  SMB_GUEST_HOST,
  SMB_GUEST_PORT,
  SMB_GUEST_SHARE,
} from '../e2e-shared/smb-fixtures.js'
import { ensureMcpClient, mcpAwaitItem, mcpNavToPath } from '../e2e-shared/mcp-client.js'
import { ensureAppReady } from './helpers.js'
import {
  cleanUpSyncSpec,
  goToSyncReview,
  makeSyncFixture,
  reopenSyncDialog,
  pickSyncMode,
  pressSyncKey,
  readFlatTree,
  resetSyncMemory,
  startSyncRun,
  syncReviewGroups,
  syncRowActions,
  type FlatTree,
  type SyncFixture,
} from './sync-helpers.js'

/** Same size on both sides: the spec compares by size, since a file written over SMB carries the upload's time. */
const SHARED: FlatTree = {
  'keep-1.txt': 'test content keep 1\n',
  'keep-2.txt': 'test content keep 2\n',
  'keep-3.txt': 'test content keep 3\n',
}
const LEFT: FlatTree = { ...SHARED, 'new-1.txt': 'test content new 1\n' }
const RIGHT: FlatTree = { ...SHARED, 'gone-1.txt': 'test content gone 1\n' }
const ROWS = [...new Set([...Object.keys(LEFT), ...Object.keys(RIGHT)])]

/**
 * Empties the right folder, the share's suite folder, on the server (GVFS caches writes, so never through the
 * mount); best-effort. The suite folder itself, as `smb.spec.ts`'s copies use it: `setupSmb` resets it, so it
 * holds only what this spec wrote.
 */
function emptyRemoteDir(): void {
  for (const name of ROWS) {
    try {
      smbGuestCommands(`del ${SMB_E2E_SUITE_DIR}/${name}`)
    } catch {
      // Not there: nothing to remove.
    }
  }
}

let fixture: SyncFixture | null = null

// macOS: mounting a share needs a permission dialog headless E2E can't approve (`smb.spec.ts` says why).
// eslint-disable-next-line @typescript-eslint/unbound-method -- conditional skip
const describeSmb = process.platform === 'darwin' ? test.describe.skip : test.describe

describeSmb('Synchronize folders: a target with no Trash', () => {
  test.describe.configure({ timeout: waitBudget(120000), retries: 1 })

  test.beforeAll(() => {
    setupSmb()
  })

  test.afterAll(() => {
    teardownSmb()
  })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await resetSyncMemory(tauriPage)
    fixture = makeSyncFixture('no-trash', LEFT, {})
    emptyRemoteDir()
    for (const [name, content] of Object.entries(RIGHT)) {
      smbWriteFile(SMB_GUEST_HOST, SMB_GUEST_PORT, SMB_GUEST_SHARE, `${SMB_E2E_SUITE_DIR}/${name}`, content)
    }
  })

  test.afterEach(async ({ tauriPage }) => {
    try {
      await cleanUpSyncSpec(tauriPage, fixture, [])
    } finally {
      emptyRemoteDir()
    }
  })

  test('the review groups the permanent delete with its reason, and the run really deletes', async ({ tauriPage }) => {
    // `setupSmb` mounts the share a moment before the first test, so wait for the mount table to show it.
    await expect.poll(() => guestMountPoint(), { timeout: waitBudget(15000) }).not.toBeNull()
    const right = await requireGuestSuite()

    // The panes first, each waited on until it lists its folder: the dialog compares what the panes show.
    await ensureMcpClient(tauriPage)
    await mcpNavToPath('left', (fixture as SyncFixture).left)
    await mcpAwaitItem('left', 'new-1.txt')
    await mcpNavToPath('right', right)
    await mcpAwaitItem('right', 'gone-1.txt', 30)
    await reopenSyncDialog(tauriPage, ROWS)
    await pickSyncMode(tauriPage, 'Mirror →')
    // Compare size: the share's copies carry the upload's time, not the left's.
    await pressSyncKey(tauriPage, 'synchronizeFolders.cycleCompareBy')
    await expect
      .poll(() => syncRowActions(tauriPage, ROWS), { timeout: waitBudget(10000) })
      .toEqual({
        'keep-1.txt': 'quiet',
        'keep-2.txt': 'quiet',
        'keep-3.txt': 'quiet',
        'new-1.txt': 'toRight',
        'gone-1.txt': 'delete:right',
      })

    await goToSyncReview(tauriPage)
    const groups = await syncReviewGroups(tauriPage)
    expect(groups.map((g) => g.title)).toEqual(['Copy to the right', 'Delete for good on the right'])
    expect(groups[1].note).toBe('1 item will be deleted. That folder has no Trash, so it can’t be brought back.')
    expect(groups[1].counts).toContain('1 file')

    await startSyncRun(tauriPage)

    // The delete really happened (nothing to take back), and the copy landed.
    await expect
      .poll(() => Object.keys(readFlatTree(right)).sort(), { timeout: waitBudget(15000) })
      .toEqual(Object.keys(LEFT).sort())
    expect(readFlatTree(right)['new-1.txt']).toBe(LEFT['new-1.txt'])
  })
})
