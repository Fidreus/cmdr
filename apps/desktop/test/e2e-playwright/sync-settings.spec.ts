/**
 * E2E for what Synchronize folders (⌥⇧F5) keeps between opens, through the real app: the knobs a person
 * changed come back on the next open (`sync-last.json`, `src/lib/sync/DETAILS.md` § "Last settings"), and a
 * preset saved with ⌘S loads again with F2 (the shared Presets control, `src/lib/presets/CLAUDE.md`).
 *
 * Nothing here writes a file: the mode stays out of reach of Start. Shared steps: `sync-helpers.ts`. Runs on
 * both lanes.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { ensureAppReady } from './helpers.js'
import {
  activeSyncMode,
  cancelSyncDialog,
  cleanUpSyncSpec,
  focusSyncGrid,
  lastSyncSettings,
  makeSyncFixture,
  openSyncDialog,
  PAIR_LEFT,
  PAIR_RIGHT,
  PAIR_ROWS as ROWS,
  pickSyncMode,
  pressSyncKey,
  reopenSyncDialog,
  resetSyncMemory,
  SYNC_DIALOG,
  syncCheckboxChecked,
  syncPresetNames,
  type SyncFixture,
} from './sync-helpers.js'
import type { PageLike } from './helpers/core.js'

const PRESET_NAME = 'test_preset_1'

let fixture: SyncFixture | null = null

/** The Presets button's loaded preset ("test_preset_1", or "test_preset_1 (edited)"), or `''`. */
function loadedPreset(page: PageLike): Promise<string> {
  return page.evaluate<string>(`(document.querySelector('${SYNC_DIALOG} .loaded-name')?.textContent || '').trim()`)
}

test.describe('Synchronize folders: remembered settings and presets', () => {
  test.describe.configure({ timeout: waitBudget(60000) })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await resetSyncMemory(tauriPage)
    fixture = makeSyncFixture('settings', PAIR_LEFT, PAIR_RIGHT)
  })

  test.afterEach(async ({ tauriPage }) => {
    await cleanUpSyncSpec(tauriPage, fixture, [])
  })

  test('a changed mode and option come back on the next open', async ({ tauriPage }) => {
    await openSyncDialog(tauriPage, fixture as SyncFixture, ROWS)
    // A first open: Compare only, Subfolders on.
    expect(await activeSyncMode(tauriPage)).toBe('Compare only')
    expect(await syncCheckboxChecked(tauriPage, 'Subfolders')).toBe(true)

    await pickSyncMode(tauriPage, 'Both ways')
    await pressSyncKey(tauriPage, 'synchronizeFolders.toggleSubfolders')
    await expect.poll(() => syncCheckboxChecked(tauriPage, 'Subfolders'), { timeout: waitBudget(5000) }).toBe(false)

    await cancelSyncDialog(tauriPage)
    // Saved on close, because a knob changed.
    await expect
      .poll(
        async () => {
          const last = await lastSyncSettings(tauriPage)
          return `${last?.mode ?? ''} ${String(last?.options?.subfolders)}`
        },
        { timeout: waitBudget(5000) },
      )
      .toBe('bothWays false')

    await reopenSyncDialog(tauriPage, ROWS)
    expect(await activeSyncMode(tauriPage)).toBe('Both ways')
    expect(await syncCheckboxChecked(tauriPage, 'Subfolders')).toBe(false)
    await cancelSyncDialog(tauriPage)
  })

  test('⌘S saves a preset and F2 loads it again', async ({ tauriPage }) => {
    await openSyncDialog(tauriPage, fixture as SyncFixture, ROWS)
    await pickSyncMode(tauriPage, 'Both ways')

    // ⌘S opens the name popover; Enter there saves.
    await pressSyncKey(tauriPage, 'synchronizeFolders.savePreset')
    await tauriPage.waitForSelector('.name-form input', waitBudget(5000))
    await tauriPage.evaluate(`(function() {
      var field = document.querySelector('.name-form input');
      field.value = ${JSON.stringify(PRESET_NAME)};
      field.dispatchEvent(new Event('input', { bubbles: true }));
      field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    })()`)
    await expect.poll(() => loadedPreset(tauriPage), { timeout: waitBudget(5000) }).toBe(PRESET_NAME)
    expect(await syncPresetNames(tauriPage)).toEqual([PRESET_NAME])

    // Another mode makes it "(edited)".
    await pickSyncMode(tauriPage, 'Mirror →')
    await expect.poll(() => loadedPreset(tauriPage), { timeout: waitBudget(5000) }).toBe(`${PRESET_NAME} (edited)`)

    // F2 opens the Presets menu; its row loads the preset, and the mode comes back.
    await focusSyncGrid(tauriPage)
    await pressSyncKey(tauriPage, 'synchronizeFolders.openPresets')
    await expect
      .poll(
        () =>
          tauriPage.evaluate<boolean>(`(function() {
            var row = [...document.querySelectorAll('[data-menu] [data-menu-row]')]
              .find(function(r) { return (r.textContent || '').includes(${JSON.stringify(PRESET_NAME)}); });
            if (!row) return false;
            row.click();
            return true;
          })()`),
        { timeout: waitBudget(5000) },
      )
      .toBeTruthy()
    await expect.poll(() => activeSyncMode(tauriPage), { timeout: waitBudget(5000) }).toBe('Both ways')
    await expect.poll(() => loadedPreset(tauriPage), { timeout: waitBudget(5000) }).toBe(PRESET_NAME)

    await cancelSyncDialog(tauriPage)
  })
})
