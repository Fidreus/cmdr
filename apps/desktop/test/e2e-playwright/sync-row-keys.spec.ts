/**
 * E2E for Synchronize folders' row keys (⌥⇧F5), through the real app: a pick past the mode's promise (F8 in
 * Update →) changes only its row, puts the warning sign on the mode's segment, shows in the review, and is
 * what the run does; and a key the mode refuses (F8 in Compare only) answers with a transient warning tooltip
 * on the row and changes nothing.
 *
 * What each mode allows and what a pick past it means are the backend's (`crates/cmdr-sync/DETAILS.md` §
 * "Picking across modes"), pinned in Rust; this suite proves the keys reach it and the answers reach the
 * screen and the disk. Shared steps: `sync-helpers.ts`. Runs on both lanes.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { ensureAppReady, pressKey } from './helpers.js'
import {
  cancelSyncDialog,
  cleanUpSyncSpec,
  goToSyncReview,
  journaledIds,
  makeSyncFixture,
  modeWarning,
  moveSyncCursorTo,
  openSyncDialog,
  PAIR_LEFT as LEFT,
  PAIR_QUIET,
  PAIR_RIGHT as RIGHT,
  PAIR_ROWS as ROWS,
  partsByKind,
  pickSyncMode,
  pressSyncKey,
  readFlatTree,
  refusalTooltip,
  resetSyncMemory,
  runParts,
  startSyncRun,
  syncReviewGroups,
  syncReviewWarnings,
  syncRowActions,
  type SyncFixture,
} from './sync-helpers.js'

let fixture: SyncFixture | null = null
/** The run's `trash` parts; the cleanup undoes them, emptying the Trash of them. */
let trashParts: string[] = []

test.describe('Synchronize folders: row keys', () => {
  test.describe.configure({ timeout: waitBudget(60000) })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await resetSyncMemory(tauriPage)
    fixture = makeSyncFixture('row-keys', LEFT, RIGHT)
    trashParts = []
  })

  test.afterEach(async ({ tauriPage }) => {
    await cleanUpSyncSpec(tauriPage, fixture, trashParts)
  })

  test('F8 in Update → deletes only that row, warns on the mode, and the run deletes only that file', async ({
    tauriPage,
  }) => {
    const sides = fixture as SyncFixture
    const before = await journaledIds(tauriPage)
    await openSyncDialog(tauriPage, sides, ROWS)
    await pickSyncMode(tauriPage, 'Update →')
    const planned = { ...PAIR_QUIET, 'bravo.txt': 'toRight', 'foxtrot.txt': 'toRight' }
    await expect.poll(() => syncRowActions(tauriPage, ROWS), { timeout: waitBudget(5000) }).toEqual(planned)
    // Update → keeps its promise so far: no sign on its segment.
    expect(await modeWarning(tauriPage, 'Update →')).toBe('')

    await moveSyncCursorTo(tauriPage, 'delta.txt')
    await pressSyncKey(tauriPage, 'synchronizeFolders.delete')

    // Only that row changes; the mode stays Update →, and its segment now wears the warning.
    await expect
      .poll(() => syncRowActions(tauriPage, ROWS), { timeout: waitBudget(5000) })
      .toEqual({ ...planned, 'delta.txt': 'delete:right' })
    await expect
      .poll(() => modeWarning(tauriPage, 'Update →'), { timeout: waitBudget(5000) })
      .toBe('Your changes delete 1 item, and Update → on its own never deletes.')

    await goToSyncReview(tauriPage)
    const groups = await syncReviewGroups(tauriPage)
    expect(groups.map((g) => g.title)).toEqual(['Copy to the right', 'Move to the Trash on the right'])
    expect(groups[1].counts).toContain('1 file')
    // The review lists the broken promise first among its warnings.
    expect((await syncReviewWarnings(tauriPage))[0]).toBe(
      'Your changes delete 1 item, and Update → on its own never deletes.',
    )

    await startSyncRun(tauriPage)
    const parts = await runParts(tauriPage, before, 2)
    trashParts = parts.filter((p) => p.kind === 'trash').map((p) => p.opId)

    // delta.txt is gone (to the Trash, one item), echo.txt stays, and the update's copies landed.
    const { 'delta.txt': _gone, ...kept } = RIGHT
    expect(readFlatTree(sides.right)).toEqual({
      ...kept,
      'bravo.txt': LEFT['bravo.txt'],
      'foxtrot.txt': LEFT['foxtrot.txt'],
    })
    expect(readFlatTree(sides.left)).toEqual(LEFT)
    expect(partsByKind(parts)).toEqual(['copy:2', 'trash:1'])
  })

  test('a refused key in Compare only answers on the row, leaves on the next key, and changes nothing', async ({
    tauriPage,
  }) => {
    const sides = fixture as SyncFixture
    await openSyncDialog(tauriPage, sides, ROWS)
    // A first open is Compare only.
    const before = await syncRowActions(tauriPage, ROWS)

    await moveSyncCursorTo(tauriPage, 'delta.txt')
    await pressSyncKey(tauriPage, 'synchronizeFolders.delete')

    // The answer stands on the cursor row as a warning tooltip...
    await expect
      .poll(() => refusalTooltip(tauriPage), { timeout: waitBudget(5000) })
      .toBe('“Compare only” changes nothing. Pick another mode to copy or delete.')
    expect(
      await tauriPage.evaluate<boolean>(`(function() {
        var tip = document.querySelector('.cmdr-tooltip.cmdr-tooltip-warning.visible');
        var row = document.querySelector('[data-dialog-id="synchronize-folders"] .column-list-row.is-under-cursor');
        if (!tip || !row) return false;
        var t = tip.getBoundingClientRect(), r = row.getBoundingClientRect();
        // Beside the row: overlapping its span across, and just above or below it.
        return t.left < r.right && t.right > r.left && (Math.abs(t.bottom - r.top) < 40 || Math.abs(t.top - r.bottom) < 40);
      })()`),
    ).toBe(true)
    // ...and nothing changed in the plan.
    expect(await syncRowActions(tauriPage, ROWS)).toEqual(before)

    // The next key takes it down.
    await pressKey(tauriPage, 'ArrowDown')
    await expect.poll(() => refusalTooltip(tauriPage), { timeout: waitBudget(5000) }).toBe('')

    await cancelSyncDialog(tauriPage)
    expect(readFlatTree(sides.left)).toEqual(LEFT)
    expect(readFlatTree(sides.right)).toEqual(RIGHT)
  })
})
