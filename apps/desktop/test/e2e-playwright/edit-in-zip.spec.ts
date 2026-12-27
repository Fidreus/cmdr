/**
 * A file inside a zip, edited in the person's own app: F4 and Enter hand the app a working copy, and
 * each save goes back into the zip.
 *
 * What a session does with every kind of save, conflict, and drop is pinned in Rust
 * (`src-tauri/src/remote_edit/tests/in_zip.rs`, `crates/cmdr-operations/src/save_back/in_zip_tests.rs`).
 * This is the way through the real app: the keys, the working copy an app really gets, the OS's own
 * file watch noticing the save, the zip on disk, and the list's words and buttons.
 *
 * The `playwright-e2e` build records the open instead of starting an app (`crate::open_mock`), so the
 * spec finds the working copy there and does the editor's part itself.
 *
 * Fixture (at $CMDR_E2E_START_PATH, recreated per test):
 *   left/
 *     sample.zip            <- a real zip: inner.txt + nested/deep.txt
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { restoreFixtureTree } from '../e2e-shared/fixture-manifest.js'
import { recreateFixtures } from '../e2e-shared/fixtures.js'
import { ensureMcpClient } from '../e2e-shared/mcp-client.js'
import {
  clearOpenedPaths,
  clickButtonByText,
  dismissAllToasts,
  ensureAppReady,
  fileExistsInFocusedPane,
  getFixtureRoot,
  getOpenedPaths,
  moveCursorToFile,
} from './helpers.js'
import { enterEntry, setArchiveEnterBehavior, settleOnFixtureLeft, type PageLike } from './archive-helpers.js'
import { defaultKey } from './helpers/registry-keys.js'
import { buildZip, readZip } from './zip-files.js'

const ORIGINAL = 'hello from inside the archive'
const CHIP = '[data-test="remote-edit-chip"]'
const LIST = '[data-edit-row]'
const MINE_AS_A_COPY = '[data-dialog-id="remote-edit-conflict"] [data-answer="saveMineAsCopy"]'
const STOP_DIALOG = '[data-dialog-id="remote-edit-stop"]'
const PUT_BACK_DIALOG = '[data-dialog-id="remote-edit-put-back"]'

const zipPath = (): string => path.join(getFixtureRoot(), 'left', 'sample.zip')

/** Every file in the zip on disk, by name. */
const filesInZip = (): Record<string, string> => readZip(fs.readFileSync(zipPath()))

/** Another app writes the whole zip anew, and puts it in the old one's place. */
function anotherAppWrites(files: Record<string, string>): void {
  const aside = `${zipPath()}.theirs`
  fs.writeFileSync(aside, buildZip(files))
  fs.renameSync(aside, zipPath())
}

/** Puts the cursor on `name`, presses `key`, and answers with the working copy the app got. */
async function openWorkingCopy(tauriPage: PageLike, name: string, key: string): Promise<string> {
  expect(await moveCursorToFile(tauriPage, name)).toBe(true)
  await tauriPage.keyboard.press(key)
  let copy: string | undefined
  await expect
    .poll(
      async () => {
        copy = (await getOpenedPaths(tauriPage)).find((opened) => opened.endsWith(`/${name}`))
        return copy !== undefined
      },
      { timeout: waitBudget(10000) },
    )
    .toBeTruthy()
  if (copy === undefined) throw new Error('unreachable: the poll found it')
  expect(copy).not.toContain('sample.zip')
  return copy
}

async function waitForText(tauriPage: PageLike, selector: string, text: string): Promise<void> {
  await expect
    .poll(
      async () =>
        tauriPage.evaluate<string>(
          `Array.from(document.querySelectorAll(${JSON.stringify(selector)})).map((e) => e.textContent).join(' ')`,
        ),
      { timeout: waitBudget(10000) },
    )
    .toContain(text)
}

/** Opens the corner item's list, unless it's open. */
async function openList(tauriPage: PageLike): Promise<void> {
  if (await tauriPage.isVisible(LIST)) return
  await tauriPage.waitForSelector(CHIP, waitBudget(5000))
  await tauriPage.click(CHIP)
  await tauriPage.waitForSelector(LIST, 5000)
}

/**
 * Stops the edit, so no session outlives its test. One step per look at the screen: while a save lands
 * or a replaced copy settles, Stop asks a question that goes away by itself once there's nothing to
 * ask, and then the row's button is the way again.
 */
async function stopEditing(tauriPage: PageLike): Promise<void> {
  await expect
    .poll(
      async () =>
        tauriPage.evaluate<boolean>(`(function () {
            var chip = document.querySelector(${JSON.stringify(CHIP)});
            if (!chip) return true;
            function press(selector, label) {
                var button = Array.from(document.querySelectorAll(selector + ' button')).find(function (b) {
                    return b.textContent.trim() === label && !b.disabled;
                });
                if (button) button.click();
                return !!button;
            }
            if (press(${JSON.stringify(STOP_DIALOG)}, 'Update zip and stop')) return false;
            if (press(${JSON.stringify(LIST)}, 'Stop editing')) return false;
            chip.click();
            return false;
        })()`),
      { timeout: waitBudget(10000) },
    )
    .toBeTruthy()
  await dismissAllToasts(tauriPage)
}

test.describe('Editing a file inside a zip in your own app', () => {
  test.beforeEach(async ({ tauriPage }) => {
    recreateFixtures(getFixtureRoot())
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await settleOnFixtureLeft(tauriPage, 'sample.zip')
    await setArchiveEnterBehavior({ zip: 'browse' })
    await clearOpenedPaths(tauriPage)
    await enterEntry(tauriPage, 'sample.zip')
    await expect
      .poll(async () => fileExistsInFocusedPane(tauriPage, 'inner.txt'), { timeout: waitBudget(5000) })
      .toBeTruthy()
  })

  test.afterEach(() => {
    restoreFixtureTree(getFixtureRoot())
  })

  test('F4: each save goes into the zip, and the original can go back', async ({ tauriPage }) => {
    const copy = await openWorkingCopy(tauriPage, 'inner.txt', defaultKey('file.edit'))
    expect(fs.readFileSync(copy, 'utf8')).toContain(ORIGINAL)
    const before = filesInZip()

    for (const text of ['the first save\n', 'the second save, longer than the first\n']) {
      fs.writeFileSync(copy, text)
      await expect.poll(() => filesInZip()['inner.txt'], { timeout: waitBudget(10000) }).toBe(text)
    }
    expect(filesInZip()).toEqual({ ...before, 'inner.txt': 'the second save, longer than the first\n' })

    await openList(tauriPage)
    await waitForText(tauriPage, LIST, 'sample.zip')
    await waitForText(tauriPage, LIST, 'In the zip since')

    await clickButtonByText(tauriPage, `${LIST} button`, 'Put back the original')
    await waitForText(tauriPage, PUT_BACK_DIALOG, 'The zip gets the version from before your edits')
    await clickButtonByText(tauriPage, `${PUT_BACK_DIALOG} button`, 'Put back the original')
    await expect.poll(filesInZip, { timeout: waitBudget(10000) }).toEqual(before)
    // The person's app has the same file as the zip.
    await expect.poll(() => fs.readFileSync(copy, 'utf8'), { timeout: waitBudget(5000) }).toContain(ORIGINAL)
    await stopEditing(tauriPage)
  })

  test('Enter: another app’s change to the same file is asked about, and one to its neighbor is kept', async ({
    tauriPage,
  }) => {
    const copy = await openWorkingCopy(tauriPage, 'inner.txt', 'Enter')
    anotherAppWrites({ ...filesInZip(), 'nested/deep.txt': 'their neighbor\n' })
    fs.writeFileSync(copy, 'mine\n')
    await expect.poll(() => filesInZip()['inner.txt'], { timeout: waitBudget(10000) }).toBe('mine\n')
    expect(filesInZip()['nested/deep.txt']).toBe('their neighbor\n')

    anotherAppWrites({ ...filesInZip(), 'inner.txt': 'theirs\n' })
    fs.writeFileSync(copy, 'mine again\n')
    await openList(tauriPage)
    await waitForText(tauriPage, LIST, 'Changed in the zip. Nothing was overwritten.')
    expect(filesInZip()['inner.txt']).toBe('theirs\n')

    await clickButtonByText(tauriPage, `${LIST} button`, 'Choose what to do')
    await tauriPage.waitForSelector(MINE_AS_A_COPY, waitBudget(5000))
    await tauriPage.click(MINE_AS_A_COPY)
    await expect
      .poll(filesInZip, { timeout: waitBudget(10000) })
      .toMatchObject({ 'inner.txt': 'theirs\n', 'inner (my edit).txt': 'mine again\n' })
    await stopEditing(tauriPage)
  })
})
