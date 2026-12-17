/**
 * E2E for Change attributes: the command's key opens the dialog over the pane's selection, the
 * keyboard changes one bit, Return confirms, the operation lands exactly that bit on every item
 * (each keeps its own value of the rest), and the completion toast's Undo puts each item back.
 * The `change_attributes` tool opens the same dialog prefilled, and nothing changes until a
 * person presses Change.
 *
 * Fixture traps:
 * - Only `file-a.txt` and `file-b.txt`, full copies. ❌ Never `bulk/`: on macOS its files are
 *   hard links into a cache every shard shares, so a mode change there leaks into other runs.
 * - The fixture manifest compares kind, size, and content, never modes, so the global
 *   `afterEach` can't see a leaked mode. The test sets its own starting modes and puts the
 *   originals back in a `finally`, after `drainOperations()`.
 */

import { waitBudget } from './wait-budget.js'
import fs from 'fs'
import path from 'path'
import { test, expect } from './fixtures.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { recreateFixtures } from '../e2e-shared/fixtures.js'
import { ensureMcpClient, expectAwaitingPerson, mcpCall } from '../e2e-shared/mcp-client.js'
import { defaultKey } from './helpers/registry-keys.js'
import {
  clickButtonByText,
  drainOperations,
  ensureAppReady,
  expectAndDismissToast,
  getFixtureRoot,
  moveCursorToFile,
  pointerClick,
  pressKey,
  waitForTransferUiToSettle,
} from './helpers.js'

const DIALOG = '[data-dialog-id="change-attributes"]'

function modeOf(file: string): number {
  return fs.statSync(file).mode & 0o7777
}

test.beforeEach(() => {
  recreateFixtures(getFixtureRoot())
})

test.afterEach(() => {
  restoreFixtureTree(getFixtureRoot())
})

test.describe('Change attributes', () => {
  test('turns Group write off on two files with different modes, keeps their difference, and undoes from the toast', async ({
    tauriPage,
  }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient()
    const left = path.join(getFixtureRoot(), 'left')
    const fileA = path.join(left, 'file-a.txt')
    const fileB = path.join(left, 'file-b.txt')
    const originals = [modeOf(fileA), modeOf(fileB)]
    try {
      // Both have Group write; they differ in Others read, which nobody touches.
      fs.chmodSync(fileA, 0o664)
      fs.chmodSync(fileB, 0o660)

      expect(await moveCursorToFile(tauriPage, 'file-a.txt')).toBe(true)
      await mcpCall('select', { pane: 'left', names: ['file-a.txt', 'file-b.txt'] })
      await pressKey(tauriPage, defaultKey('file.changeAttributes'))

      // The first box (Owner: Read) takes focus once the read lands; the grid is one Tab stop
      // with arrows inside it. Down to Group, right to Write. The injected keys carry no browser
      // default action, so Space can't toggle a native checkbox here: a pointer click on the
      // focused box does (the dialog's Space path is pinned by its component test).
      await tauriPage.waitForSelector(`${DIALOG} [role="grid"]`, waitBudget(10000))
      await expect
        .poll(
          () =>
            tauriPage.evaluate<string | null>(
              `document.activeElement?.closest('[role="grid"]') ? document.activeElement.getAttribute('aria-label') : null`,
            ),
          { timeout: waitBudget(5000) },
        )
        .toBe('Owner: Read')
      await pressKey(tauriPage, 'ArrowDown')
      await pressKey(tauriPage, 'ArrowRight')
      await expect
        .poll(() => tauriPage.evaluate<string>(`document.activeElement?.getAttribute('aria-label') ?? ''`), {
          timeout: waitBudget(3000),
        })
        .toBe('Group: Write')
      expect(await pointerClick(tauriPage, 'document.activeElement')).toBe('clicked')
      // Change turns on once a control is touched; Return presses it.
      await tauriPage.waitForSelector(`${DIALOG} button[data-dialog-default]:not([disabled])`, waitBudget(3000))
      await pressKey(tauriPage, 'Enter')

      // Each file lost exactly Group write and kept its own Others read.
      await expect.poll(() => [modeOf(fileA), modeOf(fileB)], { timeout: waitBudget(10000) }).toEqual([0o644, 0o640])
      await waitForTransferUiToSettle(tauriPage)

      // The completion toast says what changed and carries Undo, which puts both back exactly.
      await expect
        .poll(
          () =>
            tauriPage.evaluate<boolean>(
              `[...document.querySelectorAll('.toast')].some((t) => t.textContent.includes('Changed the attributes of 2 items.'))`,
            ),
          { timeout: waitBudget(5000) },
        )
        .toBe(true)
      await clickButtonByText(tauriPage, '.toast-actions button', 'Undo', waitBudget(10000))
      await expect.poll(() => [modeOf(fileA), modeOf(fileB)], { timeout: waitBudget(10000) }).toEqual([0o664, 0o660])
      await expectAndDismissToast(tauriPage, 'Put back the attributes of 2 items.', { timeout: waitBudget(10000) })
    } finally {
      await drainOperations(tauriPage)
      fs.chmodSync(fileA, originals[0])
      fs.chmodSync(fileB, originals[1])
    }
  })

  test('the change_attributes tool opens the dialog prefilled, and only a person’s Change runs it', async ({
    tauriPage,
  }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient()
    const left = path.join(getFixtureRoot(), 'left')
    const fileA = path.join(left, 'file-a.txt')
    const fileB = path.join(left, 'file-b.txt')
    const originals = [modeOf(fileA), modeOf(fileB)]
    try {
      fs.chmodSync(fileA, 0o664)
      fs.chmodSync(fileB, 0o660)

      expect(await moveCursorToFile(tauriPage, 'file-a.txt')).toBe(true)
      await mcpCall('select', { pane: 'left', names: ['file-a.txt', 'file-b.txt'] })
      const result = await mcpCall('change_attributes', { pane: 'left', symbolic: 'g-w' })
      expect(expectAwaitingPerson(result)).toBe('change-attributes')

      // Prefilled: Group write shows off, Change is ready, and nothing has changed yet.
      await tauriPage.waitForSelector(`${DIALOG} button[data-dialog-default]:not([disabled])`, waitBudget(10000))
      expect(
        await tauriPage.evaluate<string | null>(
          `document.querySelector('${DIALOG} [aria-label="Group: Write"]')?.closest('.checkbox-root')?.querySelector('.checkbox-control')?.getAttribute('data-state') ?? null`,
        ),
      ).toBe('unchecked')
      expect([modeOf(fileA), modeOf(fileB)]).toEqual([0o664, 0o660])

      expect(await pointerClick(tauriPage, `document.querySelector('${DIALOG} button[data-dialog-default]')`)).toBe(
        'clicked',
      )
      await expect.poll(() => [modeOf(fileA), modeOf(fileB)], { timeout: waitBudget(10000) }).toEqual([0o644, 0o640])
      await waitForTransferUiToSettle(tauriPage)
      await expectAndDismissToast(tauriPage, 'Changed the attributes of 2 items.', { timeout: waitBudget(5000) })
    } finally {
      await drainOperations(tauriPage)
      fs.chmodSync(fileA, originals[0])
      fs.chmodSync(fileB, originals[1])
    }
  })
})
