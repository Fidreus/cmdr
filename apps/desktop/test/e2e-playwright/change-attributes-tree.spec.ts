/**
 * E2E for Change attributes on a folder tree: "Also change what's inside" reaches exactly the kind
 * it names (files only leaves inner folders alone), smart execute puts Execute only where it
 * belongs, the toast's Undo puts every item back, and a link inside the tree is counted, never
 * changed or followed, with the done state saying so.
 *
 * Each test builds its own tree under `left/` (the afterEach's `restoreFixtureTree` removes it)
 * and a link target OUTSIDE `left/` and `right/`, which the test removes itself. Modes ride on
 * items the test made, so nothing shared can leak one (`change-attributes-helpers.ts`).
 */

import { waitBudget } from './wait-budget.js'
import fs from 'fs'
import path from 'path'
import { test, expect } from './fixtures.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { recreateFixtures } from '../e2e-shared/fixtures.js'
import { ensureMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import {
  clickButtonByText,
  dismissAllToasts,
  drainOperations,
  ensureAppReady,
  expectAndDismissToast,
  getFixtureRoot,
  moveCursorToFile,
  waitForTransferUiToSettle,
} from './helpers.js'
import {
  changeInside,
  clickBox,
  KEEP_OPEN_SETTING,
  modeOf,
  modesOf,
  openWithShortcut,
  pressChange,
  PROGRESS_DIALOG,
  toastSays,
} from './change-attributes-helpers.js'

/** Makes a folder or file at `mode`, chmodding after creation so the umask can't bend it. */
function make(kind: 'dir' | 'file', target: string, mode: number): void {
  if (kind === 'dir') fs.mkdirSync(target)
  else fs.writeFileSync(target, `${path.basename(target)}\n`)
  fs.chmodSync(target, mode)
}

/** Gives the owner everything back on a tree, so the afterEach's removal can't be refused. */
function unlockTree(root: string): void {
  if (!fs.existsSync(root)) return
  fs.chmodSync(root, 0o755)
  for (const entry of fs.readdirSync(root, { withFileTypes: true })) {
    const full = path.join(root, entry.name)
    if (entry.isSymbolicLink()) continue
    if (entry.isDirectory()) unlockTree(full)
    else fs.chmodSync(full, 0o644)
  }
}

test.beforeEach(() => {
  recreateFixtures(getFixtureRoot())
})

test.afterEach(() => {
  restoreFixtureTree(getFixtureRoot())
})

test.describe('Change attributes on a folder tree', () => {
  test('files only with smart execute: Group read and execute land on every file at any depth, execute only where it was, inner folders stay, and Undo puts each back', async ({
    tauriPage,
  }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    const tree = path.join(getFixtureRoot(), 'left', 'attrs-tree')
    const at = (rel: string) => path.join(tree, rel)
    try {
      make('dir', tree, 0o700)
      make('file', at('plain.txt'), 0o600)
      make('file', at('tool.sh'), 0o700)
      make('dir', at('sub'), 0o700)
      make('file', at('sub/deep.txt'), 0o600)
      make('file', at('sub/deep.sh'), 0o744)
      const items = ['.', 'plain.txt', 'tool.sh', 'sub', 'sub/deep.txt', 'sub/deep.sh'].map(at)
      const before = modesOf(items)

      expect(await moveCursorToFile(tauriPage, 'attrs-tree')).toBe(true)
      await openWithShortcut(tauriPage)
      await clickBox(tauriPage, 'Group: Read')
      await clickBox(tauriPage, 'Group: Execute')
      await changeInside(tauriPage, 'files', { smartExecute: true })
      await pressChange(tauriPage)

      // The selected folder always changes (and, a folder, takes Execute); the files take Read,
      // and Execute only where some Execute was already on; `sub` isn't a file, so it stays.
      await expect
        .poll(() => modesOf(items), { timeout: waitBudget(10000) })
        .toEqual([0o750, 0o640, 0o750, 0o700, 0o640, 0o754])
      await waitForTransferUiToSettle(tauriPage)

      await expect
        .poll(() => toastSays(tauriPage, 'Changed the attributes of 5 items.'), { timeout: waitBudget(5000) })
        .toBe(true)
      await clickButtonByText(tauriPage, '.toast-actions button', 'Undo', waitBudget(10000))
      await expect.poll(() => modesOf(items), { timeout: waitBudget(10000) }).toEqual(before)
      await expectAndDismissToast(tauriPage, 'Put back the attributes of 5 items.', { timeout: waitBudget(10000) })
    } finally {
      await drainOperations(tauriPage)
      unlockTree(tree)
    }
  })

  test('a link inside the tree is skipped, its target outside stays as it was, and the done state says why', async ({
    tauriPage,
  }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    const root = getFixtureRoot()
    const tree = path.join(root, 'left', 'attrs-links')
    const inside = path.join(tree, 'inside.txt')
    const link = path.join(tree, 'outside-link')
    const target = path.join(root, 'attrs-link-target.txt')
    try {
      // Neither has Others read, so the box starts off and one click turns it on.
      make('dir', tree, 0o750)
      make('file', inside, 0o600)
      make('file', target, 0o600)
      fs.symlinkSync(target, link)
      const linkModeBefore = modeOf(link)
      // The done state is where a skip is said in full, so the dialog stays up on it.
      await mcpCall('set_setting', { id: KEEP_OPEN_SETTING, value: true })

      expect(await moveCursorToFile(tauriPage, 'attrs-links')).toBe(true)
      await openWithShortcut(tauriPage)
      await clickBox(tauriPage, 'Others: Read')
      await changeInside(tauriPage, 'both', { smartExecute: false })
      await pressChange(tauriPage)

      await expect
        .poll(
          () =>
            tauriPage.evaluate<string>(`document.querySelector('${PROGRESS_DIALOG} .done-summary')?.textContent ?? ''`),
          { timeout: waitBudget(10000) },
        )
        .toContain('Skipped 1 link: Cmdr never changes or follows a link.')
      expect(modesOf([tree, inside])).toEqual([0o754, 0o604])
      expect(modeOf(target), 'the link’s target is never reached').toBe(0o600)
      expect(modeOf(link), 'the link itself is never changed').toBe(linkModeBefore)

      await clickButtonByText(tauriPage, `${PROGRESS_DIALOG} button`, 'Close')
      await expect.poll(() => tauriPage.isVisible(PROGRESS_DIALOG), { timeout: waitBudget(5000) }).toBe(false)
      await waitForTransferUiToSettle(tauriPage)
      await dismissAllToasts(tauriPage)
    } finally {
      await mcpCall('set_setting', { id: KEEP_OPEN_SETTING, value: false })
      await drainOperations(tauriPage)
      unlockTree(tree)
      fs.rmSync(target, { force: true })
    }
  })
})
