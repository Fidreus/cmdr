/**
 * E2E for Full view's toggleable columns (#2129), against the real app:
 * - each of the three routes (the header's popup, View > Columns, the command palette) shows and hides a column,
 * - the choice belongs to the tab: a new tab inherits it, then toggles on its own, and closing it leaves the first
 *   tab as it was,
 * - the choice reaches `cmdr://state` (`[columns: …]`, shown only off the default Size and Date).
 *
 * The header's popup is native on macOS, so a pick is emitted the way the backend reports one
 * (`column-helpers.ts::toggleFromHeaderPopup`); View > Columns is driven through the command its menu rows emit.
 * Persistence across a restart is pinned by the unit suites (`tab-operations.visible-columns.test.ts`,
 * `persistence-subscriber.svelte.test.ts`); this harness has no relaunch step.
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { ensureAppReady, ensureExplorerFocused, getFixtureRoot } from './helpers.js'
import { ensureMcpClient, mcpCall, mcpNavToPath, mcpReadResource } from '../e2e-shared/mcp-client.js'
import {
  DEFAULT_COLUMNS,
  expectShown,
  restoreDefaultColumns,
  toggleFromHeaderPopup,
  toggleFromMenu,
  toggleFromPalette,
} from './column-helpers.js'

const FIXTURE_SUBDIR = 'column-visibility-fixtures'

function ensureFixture(): string {
  const dir = path.join(getFixtureRoot(), FIXTURE_SUBDIR)
  fs.rmSync(dir, { recursive: true, force: true })
  fs.mkdirSync(dir, { recursive: true })
  for (let i = 0; i < 6; i++) fs.writeFileSync(path.join(dir, `file-${String(i)}.txt`), 'x'.repeat(i * 100 + 1))
  return dir
}

/** The `[columns: …]` markers on the tab lines of `cmdr://state`, one per tab that is off the default. */
async function columnMarkers(): Promise<string[]> {
  return ((await mcpReadResource('cmdr://state')).match(/\[columns: [^\]]*\]/g) ?? []).slice()
}

/** One tab back for the left pane, on default columns. */
async function restoreSingleDefaultTab(tauriPage: Parameters<typeof ensureAppReady>[0]): Promise<void> {
  await mcpCall('tab', { pane: 'left', action: 'close_others' }).catch(() => {})
  await restoreDefaultColumns(tauriPage).catch(() => {})
}

test.describe('Full view toggleable columns', () => {
  test.beforeAll(() => {
    ensureFixture()
  })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await mcpNavToPath('left', path.join(getFixtureRoot(), FIXTURE_SUBDIR))
    await mcpCall('set_view_mode', { pane: 'left', mode: 'full' })
    await expect
      .poll(
        async () =>
          tauriPage.evaluate<boolean>(`!!document.querySelector('.file-pane.is-focused [data-filename="file-0.txt"]')`),
        { timeout: waitBudget(5000) },
      )
      .toBeTruthy()
    await restoreSingleDefaultTab(tauriPage)
  })

  test.afterEach(async ({ tauriPage }) => {
    await restoreSingleDefaultTab(tauriPage)
    await ensureExplorerFocused(tauriPage).catch(() => {})
  })

  test('the header popup, View > Columns, and the palette each show and hide a column', async ({ tauriPage }) => {
    await expectShown(tauriPage, DEFAULT_COLUMNS, 'a fresh tab shows Size and Date')

    await toggleFromHeaderPopup(tauriPage, 'attributes')
    await expectShown(tauriPage, { ...DEFAULT_COLUMNS, attributes: true }, 'the popup shows Attributes')

    await toggleFromMenu(tauriPage, 'tags')
    await expectShown(tauriPage, { ...DEFAULT_COLUMNS, attributes: true, tags: true }, 'View > Columns shows Tags')

    await toggleFromPalette(tauriPage, 'size')
    await expectShown(tauriPage, { tags: true, size: false, date: true, attributes: true }, 'the palette hides Size')

    // And back, each through a different route than it came in by.
    await toggleFromMenu(tauriPage, 'attributes')
    await toggleFromPalette(tauriPage, 'tags')
    await toggleFromHeaderPopup(tauriPage, 'size')
    await expectShown(tauriPage, DEFAULT_COLUMNS, 'every column is back where it started')
  })

  test('the choice belongs to the tab: a new tab inherits it, then toggles on its own', async ({ tauriPage }) => {
    await toggleFromMenu(tauriPage, 'tags')
    await toggleFromMenu(tauriPage, 'date')
    await expectShown(tauriPage, { tags: true, size: true, date: false, attributes: false }, 'tab one: Tags, no Date')
    await expect.poll(columnMarkers, { timeout: waitBudget(5000) }).toEqual(['[columns: tags size]'])

    await mcpCall('tab', { pane: 'left', action: 'new' })
    // The new tab starts from the active tab's columns.
    await expect
      .poll(columnMarkers, { timeout: waitBudget(5000) })
      .toEqual(['[columns: tags size]', '[columns: tags size]'])
    await expectShown(tauriPage, { tags: true, size: true, date: false, attributes: false }, 'tab two inherits')

    await toggleFromMenu(tauriPage, 'attributes')
    await expectShown(tauriPage, { tags: true, size: true, date: false, attributes: true }, 'tab two adds Attributes')
    await expect
      .poll(columnMarkers, { timeout: waitBudget(5000) })
      .toEqual(['[columns: tags size]', '[columns: tags size attributes]'])

    // Closing the second tab leaves the first as it was.
    await mcpCall('tab', { pane: 'left', action: 'close' })
    await expectShown(tauriPage, { tags: true, size: true, date: false, attributes: false }, 'tab one is unchanged')
    await expect.poll(columnMarkers, { timeout: waitBudget(5000) }).toEqual(['[columns: tags size]'])
  })

  test('hiding every toggleable column leaves Name, and showing one brings it back', async ({ tauriPage }) => {
    await toggleFromMenu(tauriPage, 'size')
    await toggleFromMenu(tauriPage, 'date')
    await expectShown(tauriPage, { tags: false, size: false, date: false, attributes: false }, 'all off')
    await expect.poll(columnMarkers, { timeout: waitBudget(5000) }).toEqual(['[columns: none]'])
    // The rows still draw.
    expect(
      await tauriPage.evaluate<boolean>(
        `!!document.querySelector('.file-pane.is-focused [data-filename="file-0.txt"]')`,
      ),
    ).toBe(true)

    await toggleFromHeaderPopup(tauriPage, 'size')
    await expectShown(tauriPage, { tags: false, size: true, date: false, attributes: false }, 'Size is back')
  })
})
