/**
 * E2E for the Tags and Attributes columns and their sorts (#2129), in a real tagged folder (macOS: Finder tags and
 * BSD flags are macOS facts, so the whole file skips elsewhere):
 * - Name's dots leave the Name cell exactly while the Tags column shows, and come back when it hides,
 * - the Tags column draws a system color tag as a dot with no text and a named tag as a pill with its name; Name's
 *   dots carry a tooltip listing the tags; the Attributes cell shows `rw-r--r-- L` on a Locked file,
 * - sorting by Tags (untagged last in BOTH directions) and by Attributes (a locked file on top, plain ones last
 *   ascending) works from the Full and the Brief headers,
 * - a Tags sort that waits on tags shows "Reading tags…", and Escape sorts back by the previous column.
 *
 * The hold is slowed with `set_test_tag_read_delay` (`docs/testing.md` § "E2E env-var hooks"): a tiny fixture would
 * settle before anything could be looked at or cancelled.
 */

import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { dispatchMenuCommand, ensureAppReady, ensureExplorerFocused, pressKey } from './helpers.js'
import { ensureMcpClient, mcpCall, mcpNavToPath } from '../e2e-shared/mcp-client.js'
import {
  activeSortHeader,
  cellText,
  clickSortHeader,
  ensureColumnsFixture,
  openFixtureInLeftPane,
  PANE,
  removeColumnsFixture,
  restoreDefaultColumns,
  toggleFromMenu,
  visibleFileNames,
} from './column-helpers.js'

type Page = Parameters<typeof ensureAppReady>[0]

const UNTAGGED = ['a-plain.txt', 'b-plain.txt', 'c-locked.txt']

// eslint-disable-next-line @typescript-eslint/unbound-method -- conditional skip
const describeMac = process.platform === 'darwin' ? test.describe : test.describe.skip

async function setTagReadDelay(tauriPage: Page, ms: number | null): Promise<void> {
  await tauriPage.evaluate(
    `window.__TAURI_INTERNALS__.invoke('set_test_tag_read_delay', { ms: ${JSON.stringify(ms)} })`,
  )
}

/** The file names in list order, once `expected` of them are on screen. */
async function orderOnceSettled(tauriPage: Page, firstName: string): Promise<string[]> {
  await expect.poll(async () => (await visibleFileNames(tauriPage))[0], { timeout: waitBudget(8000) }).toBe(firstName)
  return visibleFileNames(tauriPage)
}

/** What a row's Tags cell draws: its dot count, its pills' names, and all its text. */
async function tagsCellShape(
  tauriPage: Page,
  fileName: string,
): Promise<{ dots: number; pills: string[]; text: string } | null> {
  return tauriPage.evaluate(`(function () {
        var row = document.querySelector('${PANE} .file-entry[data-filename=${JSON.stringify(fileName)}]');
        var cell = row ? row.querySelector('.col-tags') : null;
        if (!cell) return null;
        return {
          dots: cell.querySelectorAll('.tag-dot').length,
          pills: Array.from(cell.querySelectorAll('.tag-pill')).map(function (p) { return p.textContent.trim(); }),
          text: cell.textContent.replace(/\\s+/g, ' ').trim(),
        };
    })()`)
}

/** The accessible label (the hover tooltip's text) on a Name cell's dots, or null with no dots. */
async function nameDotsLabel(tauriPage: Page, fileName: string): Promise<string | null> {
  return tauriPage.evaluate<string | null>(`(function () {
        var el = document.querySelector('${PANE} .file-entry[data-filename=${JSON.stringify(fileName)}] .tag-dots');
        return el ? el.getAttribute('aria-label') : null;
    })()`)
}

async function backToNameSort(tauriPage: Page): Promise<void> {
  await dispatchMenuCommand(tauriPage, 'sort.byName')
  await expect.poll(async () => (await activeSortHeader(tauriPage))?.label, { timeout: waitBudget(8000) }).toBe('Name')
  // The first press may have flipped the direction of a Name sort already active.
  if (!(await activeSortHeader(tauriPage))?.ascending) await dispatchMenuCommand(tauriPage, 'sort.byName')
}

describeMac('Tags and Attributes columns in a tagged folder', () => {
  let fixtureDir = ''

  test.beforeAll(() => {
    fixtureDir = ensureColumnsFixture()
  })

  test.afterAll(() => {
    removeColumnsFixture()
  })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await mcpCall('tab', { pane: 'left', action: 'close_others' }).catch(() => {})
    await mcpCall('set_setting', { id: 'listing.showTags', value: true })
    await openFixtureInLeftPane(tauriPage, fixtureDir, 'full', mcpNavToPath)
    await restoreDefaultColumns(tauriPage)
    await backToNameSort(tauriPage)
  })

  test.afterEach(async ({ tauriPage }) => {
    await setTagReadDelay(tauriPage, null).catch(() => {})
    await mcpCall('set_view_mode', { pane: 'left', mode: 'full' }).catch(() => {})
    await restoreDefaultColumns(tauriPage).catch(() => {})
    await backToNameSort(tauriPage).catch(() => {})
    await ensureExplorerFocused(tauriPage).catch(() => {})
  })

  test('the dots leave Name exactly while the Tags column shows', async ({ tauriPage }) => {
    const nameDots = `${PANE} .file-entry[data-filename="m-red.txt"] .tag-dots`
    await expect
      .poll(async () => tauriPage.evaluate<boolean>(`!!document.querySelector('${nameDots}')`), {
        message: 'Name shows the red tag as dots while the column is hidden',
        timeout: waitBudget(8000),
      })
      .toBeTruthy()

    // While the column is hidden, the dots' hover label lists the tag by name.
    expect(await nameDotsLabel(tauriPage, 'm-red.txt')).toBe('Red')

    await toggleFromMenu(tauriPage, 'tags')
    // A system color tag is a dot with no text, a named tag is a pill with its name.
    await expect
      .poll(async () => tagsCellShape(tauriPage, 'm-red.txt'), { timeout: waitBudget(8000) })
      .toEqual({ dots: 1, pills: [], text: '' })
    expect(await tagsCellShape(tauriPage, 'z-blue.txt')).toEqual({ dots: 1, pills: [], text: '' })
    expect(await tagsCellShape(tauriPage, 'k-work.txt')).toEqual({ dots: 0, pills: ['Work'], text: 'Work' })
    expect(await tagsCellShape(tauriPage, 'a-plain.txt')).toEqual({ dots: 0, pills: [], text: '' })
    expect(await tauriPage.evaluate<boolean>(`!!document.querySelector('${nameDots}')`)).toBe(false)

    await toggleFromMenu(tauriPage, 'tags')
    await expect
      .poll(async () => tauriPage.evaluate<boolean>(`!!document.querySelector('${nameDots}')`), {
        message: 'the dots come back to Name when the column hides',
        timeout: waitBudget(5000),
      })
      .toBeTruthy()
  })

  test('the Attributes cell shows the mode and the Locked letter on a locked file', async ({ tauriPage }) => {
    await toggleFromMenu(tauriPage, 'attributes')
    await expect
      .poll(async () => cellText(tauriPage, 'c-locked.txt', 'attributes'), { timeout: waitBudget(8000) })
      .toMatch(/^rw-r--r-- L$/)
    expect(await cellText(tauriPage, 'a-plain.txt', 'attributes')).toBe('rw-r--r--')
  })

  test('Full: sorting by Tags puts untagged rows last in both directions', async ({ tauriPage }) => {
    await toggleFromMenu(tauriPage, 'tags')
    await clickSortHeader(tauriPage, 'Tags')

    const ascending = await orderOnceSettled(tauriPage, 'z-blue.txt')
    expect(ascending.slice(0, 3)).toEqual(['z-blue.txt', 'm-red.txt', 'k-work.txt'])
    expect([...ascending.slice(3)].sort()).toEqual(UNTAGGED)
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Tags', ascending: true })

    await clickSortHeader(tauriPage, 'Tags')
    const descending = await orderOnceSettled(tauriPage, 'k-work.txt')
    expect(descending.slice(0, 3)).toEqual(['k-work.txt', 'm-red.txt', 'z-blue.txt'])
    expect([...descending.slice(3)].sort()).toEqual(UNTAGGED)
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Tags', ascending: false })
  })

  test('Full: sorting by Attributes puts the locked file on top, then plain files first when flipped', async ({
    tauriPage,
  }) => {
    await toggleFromMenu(tauriPage, 'attributes')
    await clickSortHeader(tauriPage, 'Attributes')

    // Descending is the first click: the special items first.
    const descending = await orderOnceSettled(tauriPage, 'c-locked.txt')
    expect(descending[0]).toBe('c-locked.txt')
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Attributes', ascending: false })

    await clickSortHeader(tauriPage, 'Attributes')
    await expect
      .poll(async () => (await visibleFileNames(tauriPage)).at(-1), { timeout: waitBudget(8000) })
      .toBe('c-locked.txt')
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Attributes', ascending: true })
  })

  test('hiding the column you sort by keeps the sort', async ({ tauriPage }) => {
    await toggleFromMenu(tauriPage, 'tags')
    await clickSortHeader(tauriPage, 'Tags')
    await orderOnceSettled(tauriPage, 'z-blue.txt')

    await toggleFromMenu(tauriPage, 'tags')
    // No header carries the caret now, and the order holds.
    await expect.poll(async () => await activeSortHeader(tauriPage), { timeout: waitBudget(5000) }).toBeNull()
    expect((await visibleFileNames(tauriPage)).slice(0, 3)).toEqual(['z-blue.txt', 'm-red.txt', 'k-work.txt'])
  })

  test('Brief: the header offers Tags and Attributes sorts, and they order the rows', async ({ tauriPage }) => {
    await mcpCall('set_view_mode', { pane: 'left', mode: 'brief' })
    await expect
      .poll(async () => (await visibleFileNames(tauriPage)).includes('a-plain.txt'), { timeout: waitBudget(5000) })
      .toBeTruthy()

    await clickSortHeader(tauriPage, 'Tags')
    const byTags = await orderOnceSettled(tauriPage, 'z-blue.txt')
    expect(byTags.slice(0, 3)).toEqual(['z-blue.txt', 'm-red.txt', 'k-work.txt'])
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Tags', ascending: true })

    await clickSortHeader(tauriPage, 'Attributes')
    const byAttributes = await orderOnceSettled(tauriPage, 'c-locked.txt')
    expect(byAttributes[0]).toBe('c-locked.txt')
    expect(await activeSortHeader(tauriPage)).toEqual({ label: 'Attributes', ascending: false })
  })

  test('a Tags sort that waits on tags says "Reading tags…", and Escape sorts back', async ({ tauriPage }) => {
    // Hide every consumer of tags, so the sort itself starts the read, and slow each chunk of it.
    await mcpCall('set_setting', { id: 'listing.showTags', value: false })
    await setTagReadDelay(tauriPage, 6000)
    try {
      await dispatchMenuCommand(tauriPage, 'sort.byTags')
      await expect
        .poll(
          async () =>
            tauriPage.evaluate<string>(
              `(function () { var el = document.querySelector('${PANE} .loading-container'); return el ? el.textContent : ''; })()`,
            ),
          { message: 'the loading cover names the wait', timeout: waitBudget(8000) },
        )
        .toMatch(/Reading tags/)
      // The rows it covers are the ones the pane showed before: still by name.
      expect((await visibleFileNames(tauriPage))[0]).toBe('a-plain.txt')

      await pressKey(tauriPage, 'Escape')
      await expect
        .poll(async () => tauriPage.evaluate<boolean>(`!!document.querySelector('${PANE} .loading-container')`), {
          message: 'Escape takes the cover away',
          timeout: waitBudget(8000),
        })
        .toBe(false)
      // The pane sorted back by what it showed before the pick, and its menus say so.
      await expect
        .poll(async () => (await activeSortHeader(tauriPage))?.label, { timeout: waitBudget(8000) })
        .toBe('Name')
      expect((await visibleFileNames(tauriPage))[0]).toBe('a-plain.txt')
    } finally {
      await setTagReadDelay(tauriPage, null)
      await mcpCall('set_setting', { id: 'listing.showTags', value: true })
    }
  })
})
