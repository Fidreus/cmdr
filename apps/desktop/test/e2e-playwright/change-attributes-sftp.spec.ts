/**
 * E2E for Change attributes on a real SFTP server: the same dialog over a remote pane turns
 * Group write off on two files with different modes, each keeps the rest of its own mode, and the
 * toast's Undo puts both back. Every mode is read and set through the fixture's side door (`ssh`),
 * never through the app under test.
 *
 * Needs the SFTP fixture's `e2e` mode, which both Playwright lanes lease
 * (`apps/desktop/test/sftp-servers/README.md`). The server is added through the sheet and
 * forgotten in the test's `finally`, since the app is shared by every spec on the shard.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { initMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import { sftpFixture, uniqueScratchDir } from '../e2e-shared/server-fixtures.js'
import {
  clickButtonByText,
  drainOperations,
  ensureAppReady,
  expectAndDismissToast,
  getFixtureRoot,
  moveCursorToFile,
  pressKey,
  waitForTransferUiToSettle,
} from './helpers.js'
import {
  addServerThroughSheet,
  cancelSheet,
  focusSide,
  forgetServer,
  openServerInPane,
  requireSavedServer,
  SERVER_PASSWORD,
} from './server-ops-helpers.js'
import { clickBox, focusedName, openWithShortcut, pressChange, toastSays } from './change-attributes-helpers.js'

const fixture = sftpFixture()
const dir = uniqueScratchDir('sftp')
const fileA = `${dir}/remote-a.txt`
const fileB = `${dir}/remote-b.txt`

test.describe.configure({ timeout: waitBudget(90_000) })

test.describe('Change attributes on an SFTP server', () => {
  test.beforeAll(() => {
    fixture.writeFile(fileA, 'a\n')
    fixture.writeFile(fileB, 'b\n')
  })

  test.afterAll(() => {
    fixture.remove(dir)
  })

  test.beforeEach(async ({ tauriPage }) => {
    await initMcpClient(tauriPage)
    await ensureAppReady(tauriPage)
  })

  test.afterEach(async ({ tauriPage }) => {
    await drainOperations(tauriPage)
    await cancelSheet(tauriPage).catch(() => undefined)
    restoreFixtureTree(getFixtureRoot())
  })

  test('turns Group write off on two remote files, keeps their difference, and undoes from the toast', async ({
    tauriPage,
  }) => {
    try {
      fixture.chmod(fileA, 0o664)
      fixture.chmod(fileB, 0o660)
      await forgetServer(tauriPage, fixture)
      expect(await addServerThroughSheet(tauriPage, fixture, dir, SERVER_PASSWORD)).toBe('closed')
      const volumeId = (await requireSavedServer(tauriPage, fixture)).places[0].volumeId
      await ensureAppReady(tauriPage)
      await openServerInPane(tauriPage, 'left', volumeId, 'remote-a.txt')
      await focusSide(tauriPage, 'left')

      expect(await moveCursorToFile(tauriPage, 'remote-a.txt')).toBe(true)
      await mcpCall('select', { pane: 'left', names: ['remote-a.txt', 'remote-b.txt'] })
      await openWithShortcut(tauriPage)
      await pressKey(tauriPage, 'ArrowDown')
      await pressKey(tauriPage, 'ArrowRight')
      await expect.poll(() => focusedName(tauriPage), { timeout: waitBudget(3000) }).toBe('Group: Write')
      await clickBox(tauriPage, 'Group: Write')
      await pressChange(tauriPage)

      const modes = () => [fixture.modeOf(fileA), fixture.modeOf(fileB)]
      await expect.poll(modes, { timeout: waitBudget(15000) }).toEqual([0o644, 0o640])
      await waitForTransferUiToSettle(tauriPage)
      await expect
        .poll(() => toastSays(tauriPage, 'Changed the attributes of 2 items.'), { timeout: waitBudget(5000) })
        .toBe(true)
      await clickButtonByText(tauriPage, '.toast-actions button', 'Undo', waitBudget(10000))
      await expect.poll(modes, { timeout: waitBudget(15000) }).toEqual([0o664, 0o660])
      await expectAndDismissToast(tauriPage, 'Put back the attributes of 2 items.', { timeout: waitBudget(10000) })
    } finally {
      await drainOperations(tauriPage)
      await ensureAppReady(tauriPage)
      await forgetServer(tauriPage, fixture)
    }
  })
})
