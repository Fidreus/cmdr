/**
 * E2E for editing an SFTP server's files in the person's own app (#2577): F4 or Enter in a pane, a
 * save by "the editor" (this spec, writing to the working copy), and what the server holds after,
 * read through the fixture's side door.
 *
 * The `playwright-e2e` build records what it would hand to an app (`crate::open_mock`), so the working
 * copy's path comes from `getOpenedPaths`.
 *
 * What it leaves to Rust, since the suite shares one app process and can't restart it: an edit that's
 * kept over a quit and found at the next launch
 * (`src-tauri/src/remote_edit/tests/mod.rs::an_edit_kept_at_the_quit_is_there_at_the_next_launch`). The
 * quit QUESTION is here, answered with Cancel.
 *
 * Needs the SFTP fixture's `e2e` mode, as `server-ops-sftp.spec.ts` does. The app dials it through a
 * proxy of this spec's own, which is what takes the server away in the dropped-connection test.
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { startCuttableProxy, type CuttableProxy } from '../e2e-shared/cuttable-proxy.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { initMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import { SERVER_USERNAME, sftpFixture, uniqueScratchDir, type SftpFixture } from '../e2e-shared/server-fixtures.js'
import {
  clearOpenedPaths,
  clickButtonByText,
  dismissAllToasts,
  drainOperations,
  ensureAppReady,
  ensureExplorerFocused,
  escapeOverlayUntilGone,
  getFixtureRoot,
} from './helpers.js'
import {
  answerConflict,
  CHIP,
  cursorAndSelection,
  edit,
  leaveList,
  LIST,
  openIn,
  openList,
  pressInList,
  saveByRename,
  stopEditing,
  untilChipSays,
  workingCopies,
} from './remote-edit-helpers.js'
import {
  addServerThroughSheet,
  cancelSheet,
  focusSide,
  forgetServer,
  openServerInPane,
  requireSavedServer,
  SERVER_PASSWORD,
  type PageLike,
} from './server-ops-helpers.js'

const ORIGINAL = 'listen 80;\n'
const MODE = 0o640
const PUT_BACK = '[data-dialog-id="remote-edit-put-back"]'
const QUIT = '[data-dialog-id="quit-confirmation"]'
const LOG = '[data-dialog-id="operation-log"]'

const direct = sftpFixture()
const dir = uniqueScratchDir('sftp')
const at = (name: string): string => `${dir}/${name}`

let proxy: CuttableProxy
/** The fixture as the app sees it: the same server, behind the proxy. */
let fixture: SftpFixture

const onServer = (name: string): string | null => direct.readFile(at(name))?.toString('utf-8') ?? null

async function serverHolds(name: string, content: string): Promise<void> {
  await expect
    .poll(() => onServer(name), { timeout: waitBudget(20_000), message: `${name} on the server` })
    .toBe(content)
}

/** The newest edit in the operation log, which can still be undone. */
async function undoableEdit(tauriPage: PageLike): Promise<string> {
  const entries = await tauriPage.evaluate<{ opId: string; kind: string; rollbackState: string }[]>(
    `window.__TAURI_INTERNALS__.invoke('get_recent_operation_log_entries', { limit: 5, offset: 0 })`,
  )
  const newest = entries.find((entry) => entry.kind === 'edit')
  expect(newest?.rollbackState).toBe('rollbackable')
  return newest?.opId ?? ''
}

test.describe.configure({ timeout: waitBudget(120_000) })

test.describe('Editing files on an SFTP server in another app', () => {
  test.beforeAll(async () => {
    proxy = await startCuttableProxy(direct.host, direct.port)
    fixture = {
      ...direct,
      host: '127.0.0.1',
      port: proxy.port,
      addressFor: (rel) => `sftp://${SERVER_USERNAME}@127.0.0.1:${String(proxy.port)}/srv/data/${rel}`,
    }
  })

  test.afterAll(async () => {
    direct.remove(dir)
    await proxy.close()
  })

  test.beforeEach(async ({ tauriPage }) => {
    direct.remove(dir)
    for (const name of ['site.conf', 'notes.txt']) {
      direct.writeFile(at(name), ORIGINAL)
      direct.chmod(at(name), MODE)
    }
    await initMcpClient(tauriPage)
    await ensureAppReady(tauriPage)
    await forgetServer(tauriPage, fixture)
    expect(await addServerThroughSheet(tauriPage, fixture, dir, SERVER_PASSWORD)).toBe('closed')
    const { volumeId } = (await requireSavedServer(tauriPage, fixture)).places[0]
    await ensureAppReady(tauriPage)
    await openServerInPane(tauriPage, 'left', volumeId, 'site.conf')
    await focusSide(tauriPage, 'left')
  })

  test.afterEach(async ({ tauriPage }) => {
    proxy.restore()
    await cancelSheet(tauriPage).catch(() => undefined)
    await stopEditing(tauriPage)
    await drainOperations(tauriPage)
    await dismissAllToasts(tauriPage)
    await ensureAppReady(tauriPage)
    await forgetServer(tauriPage, fixture)
    restoreFixtureTree(getFixtureRoot())
  })

  test('F4 opens a copy, and each way of saving reaches the server with the file’s mode kept', async ({
    tauriPage,
  }) => {
    const copy = await edit(tauriPage, 'site.conf')
    expect(path.basename(copy)).toBe('site.conf')
    expect(fs.readFileSync(copy, 'utf-8')).toBe(ORIGINAL)
    await untilChipSays(tauriPage, 'Editing 1 file')

    fs.writeFileSync(copy, 'saved in place\n')
    await serverHolds('site.conf', 'saved in place\n')
    saveByRename(copy, 'saved by rename\n')
    await serverHolds('site.conf', 'saved by rename\n')
    expect(direct.modeOf(at('site.conf'))).toBe(MODE)
    expect(direct.list(dir)).toEqual(['notes.txt', 'site.conf'])
  })

  test('saves leave the cursor and the selection on the file', async ({ tauriPage }) => {
    // The one with a file below it, which the cursor used to jump to.
    const copy = await edit(tauriPage, 'notes.txt')
    await mcpCall('select', { pane: 'left', names: ['notes.txt', 'site.conf'] })
    const before = { cursor: 'notes.txt', selected: 2 }
    await expect.poll(() => cursorAndSelection(tauriPage), { timeout: waitBudget(5000) }).toEqual(before)
    for (const content of ['once\n', 'twice, and longer\n']) {
      fs.writeFileSync(copy, content)
      await serverHolds('notes.txt', content)
      // The pane has heard of the save once it shows the new size.
      const size = `(function () {
        var row = document.querySelector('.file-pane.is-focused .file-entry[data-filename="notes.txt"]');
        return row !== null && row.textContent.includes('${String(content.length)} bytes');
      })()`
      await expect.poll(() => tauriPage.evaluate<boolean>(size), { timeout: waitBudget(10_000) }).toBe(true)
      expect(await cursorAndSelection(tauriPage)).toEqual(before)
    }
  })

  test('Enter shows nothing until the first save, and opens every selected file', async ({ tauriPage }) => {
    const copy = await openIn(tauriPage, 'site.conf', 'Enter')
    expect(await tauriPage.isVisible(CHIP)).toBe(false)
    fs.writeFileSync(copy, 'from Enter\n')
    await serverHolds('site.conf', 'from Enter\n')
    await untilChipSays(tauriPage, 'Editing 1 file')

    await mcpCall('set_setting', { id: 'behavior.enterOpensSelection', value: true })
    try {
      await clearOpenedPaths(tauriPage)
      await mcpCall('select', { pane: 'left', names: ['site.conf', 'notes.txt'] })
      await ensureExplorerFocused(tauriPage)
      await tauriPage.keyboard.press('Enter')
      const names = (await workingCopies(tauriPage, 2)).map((opened) => path.basename(opened))
      expect(names.sort()).toEqual(['notes.txt', 'site.conf'])
    } finally {
      await mcpCall('set_setting', { id: 'behavior.enterOpensSelection', value: false })
    }
  })

  test('a change on the server is a question, and both answers do what they say', async ({ tauriPage }) => {
    const copy = await edit(tauriPage, 'site.conf')
    direct.writeFile(at('site.conf'), 'theirs, first\n')
    fs.writeFileSync(copy, 'mine, first\n')
    await answerConflict(tauriPage, 'saveMineAsCopy')
    await serverHolds('site (my edit).conf', 'mine, first\n')
    expect(onServer('site.conf')).toBe('theirs, first\n')

    // The app goes on with the copy it has, which is the new file's now.
    await untilChipSays(tauriPage, 'Editing 1 file')
    direct.writeFile(at('site (my edit).conf'), 'theirs, second\n')
    fs.writeFileSync(copy, 'mine, second\n')
    await untilChipSays(tauriPage, 'Changed elsewhere')
    expect(onServer('site (my edit).conf')).toBe('theirs, second\n')
    await answerConflict(tauriPage, 'replaceServers')
    await serverHolds('site (my edit).conf', 'mine, second\n')
    expect(onServer('site.conf')).toBe('theirs, first\n')
  })

  test('the original goes back from the list, and from the operation log after stopping', async ({ tauriPage }) => {
    const putBack = async (): Promise<void> => {
      await expect.poll(async () => tauriPage.isVisible(PUT_BACK), { timeout: waitBudget(5000) }).toBeTruthy()
      await clickButtonByText(tauriPage, `${PUT_BACK} button`, 'Put back the original', waitBudget(20_000))
      await expect.poll(async () => tauriPage.isVisible(PUT_BACK), { timeout: waitBudget(20_000) }).toBeFalsy()
    }
    const copy = await edit(tauriPage, 'site.conf')
    fs.writeFileSync(copy, 'a mistake\n')
    await serverHolds('site.conf', 'a mistake\n')
    await pressInList(tauriPage, 'Put back the original')
    await putBack()
    await leaveList(tauriPage)
    await serverHolds('site.conf', ORIGINAL)
    await expect.poll(() => fs.readFileSync(copy, 'utf-8'), { timeout: waitBudget(10_000) }).toBe(ORIGINAL)

    // Another file, so its log entry is the newest one that can be undone.
    const notes = await edit(tauriPage, 'notes.txt')
    fs.writeFileSync(notes, 'another mistake\n')
    await serverHolds('notes.txt', 'another mistake\n')
    await stopEditing(tauriPage)
    expect(fs.existsSync(notes)).toBe(false)

    await tauriPage.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:event|emit', {
      event: 'execute-command', payload: { commandId: 'log.operationLog' }
    })`)
    // By its entry's id, ❌ never by its words: a long summary is cut in the middle.
    const opId = await undoableEdit(tauriPage)
    const shown = `(function () {
      var item = document.querySelector('${LOG} .op-list [data-op-id="${opId}"]');
      var row = item && item.closest('.column-list-row');
      if (row && !document.getElementById('op-head-${opId}')) row.click();
      return document.getElementById('op-head-${opId}') !== null;
    })()`
    await expect.poll(() => tauriPage.evaluate<boolean>(shown), { timeout: waitBudget(10_000) }).toBe(true)
    await clickButtonByText(tauriPage, `${LOG} button`, 'Roll back', waitBudget(10_000))
    await putBack()
    await serverHolds('notes.txt', ORIGINAL)
    expect(direct.modeOf(at('notes.txt'))).toBe(MODE)
    await escapeOverlayUntilGone(tauriPage, LOG)
  })

  test('a save made while the server is away goes up by itself once it’s back', async ({ tauriPage }) => {
    const copy = await edit(tauriPage, 'site.conf')
    proxy.cut()
    fs.writeFileSync(copy, 'saved offline\n')
    await untilChipSays(tauriPage, 'Waiting to save back')
    expect(onServer('site.conf')).toBe(ORIGINAL)
    await openList(tauriPage)
    expect(await tauriPage.textContent(LIST), 'nobody has to wait for the next try').toContain('Upload now')
    await escapeOverlayUntilGone(tauriPage, LIST)
    proxy.restore()
    await expect.poll(() => onServer('site.conf'), { timeout: waitBudget(60_000) }).toBe('saved offline\n')
    await untilChipSays(tauriPage, 'Editing 1 file')
  })

  test('quitting with an unsent edit asks, and Cancel leaves it as it was', async ({ tauriPage }) => {
    const copy = await edit(tauriPage, 'site.conf')
    await openList(tauriPage)
    await tauriPage.click(`${LIST} [role="switch"]`)
    await escapeOverlayUntilGone(tauriPage, LIST)
    fs.writeFileSync(copy, 'not yet\n')
    // ❗ The gate holds because of this edit. Without it, the next line would end the suite's app.
    await untilChipSays(tauriPage, 'Edits not saved back')

    await mcpCall('quit', {})
    await expect.poll(async () => tauriPage.isVisible(QUIT), { timeout: waitBudget(5000) }).toBeTruthy()
    const words = (await tauriPage.textContent(QUIT)) ?? ''
    await clickButtonByText(tauriPage, `${QUIT} button`, 'Cancel')
    await expect.poll(async () => tauriPage.isVisible(QUIT), { timeout: waitBudget(5000) }).toBeFalsy()
    for (const said of ['site.conf', 'Upload and quit', 'Quit and keep for later']) expect(words).toContain(said)

    expect(onServer('site.conf')).toBe(ORIGINAL)
    await pressInList(tauriPage, 'Upload now')
    await serverHolds('site.conf', 'not yet\n')
  })
})
