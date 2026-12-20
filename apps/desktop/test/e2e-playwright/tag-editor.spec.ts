/**
 * E2E for the tag editor (#2131), on the real disk (macOS: Finder tags are a macOS fact, so the whole file skips
 * elsewhere):
 * - ⌃T opens the popover at the cursor row; a typed name becomes a new tag with ⌘Return, Return applies it as one
 *   write, and the toast's Undo puts the file's tags back;
 * - Return on a typed name that matches an existing tag picks that tag instead of making a near-duplicate;
 * - ⌘R opens the rename dialog, which counts before it runs and renames the tag across the folder.
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import {
  clickButtonByText,
  dismissAllToasts,
  dismissOverlay,
  dispatchMenuCommand,
  ensureAppReady,
  ensureExplorerFocused,
  moveCursorToFile,
  waitForTransferUiToSettle,
} from './helpers.js'
import { ensureMcpClient, mcpCall, mcpNavToPath } from '../e2e-shared/mcp-client.js'
import { ensureColumnsFixture, openFixtureInLeftPane, removeColumnsFixture } from './column-helpers.js'

type Page = Parameters<typeof ensureAppReady>[0]

// eslint-disable-next-line @typescript-eslint/unbound-method -- conditional skip
const describeMac = process.platform === 'darwin' ? test.describe : test.describe.skip

const EDITOR = '[data-testid="tag-editor"]'
const FIELD = `${EDITOR} [role="combobox"]`

/** The tags on `file` as Finder stores them (`Name\nN` strings), read off the disk. */
function tagsOnDisk(file: string): string[] {
  let hex: string
  try {
    hex = execFileSync('xattr', ['-px', 'com.apple.metadata:_kMDItemUserTags', file], { encoding: 'utf8' })
  } catch {
    return []
  }
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'cmdr-tag-e2e-'))
  const plistFile = path.join(scratch, 'tags.plist')
  fs.writeFileSync(plistFile, Buffer.from(hex.replace(/\s+/g, ''), 'hex'))
  const json = execFileSync('plutil', ['-convert', 'json', '-o', '-', plistFile], { encoding: 'utf8' })
  fs.rmSync(scratch, { recursive: true, force: true })
  return JSON.parse(json) as string[]
}

async function openEditorOn(tauriPage: Page, fileName: string): Promise<void> {
  expect(await moveCursorToFile(tauriPage, fileName)).toBeTruthy()
  await dispatchMenuCommand(tauriPage, 'tags.edit')
  await expect
    .poll(async () => tauriPage.evaluate<boolean>(`!!document.querySelector('${FIELD}')`), {
      message: 'the tag editor opens with its field',
      timeout: waitBudget(8000),
    })
    .toBeTruthy()
  // Its rows appear once the selection's tags are read.
  await expect
    .poll(async () => tauriPage.evaluate<number>(`document.querySelectorAll('${EDITOR} [role="option"]').length`), {
      timeout: waitBudget(8000),
    })
    .toBeGreaterThan(0)
}

async function typeInField(tauriPage: Page, text: string): Promise<void> {
  await tauriPage.fill(FIELD, text)
}

async function editorIsOpen(tauriPage: Page): Promise<boolean> {
  return tauriPage.evaluate<boolean>(`!!document.querySelector('${EDITOR}')`)
}

describeMac('Tag editor', () => {
  let fixtureDir = ''

  test.beforeEach(async ({ tauriPage }) => {
    fixtureDir = ensureColumnsFixture()
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await openFixtureInLeftPane(tauriPage, fixtureDir, 'full', mcpNavToPath)
  })

  test.afterEach(async ({ tauriPage }) => {
    if (await editorIsOpen(tauriPage).catch(() => false)) await dismissOverlay(tauriPage).catch(() => {})
    await waitForTransferUiToSettle(tauriPage).catch(() => {})
    // The apply's toast (with its Undo) and the undo's own outlive the test.
    await dismissAllToasts(tauriPage).catch(() => {})
    await mcpCall('nav_to_parent', { pane: 'left' }).catch(() => {})
    await ensureExplorerFocused(tauriPage).catch(() => {})
    removeColumnsFixture()
  })

  test('creates a tag with ⌘Return, applies it with Return, and Undo puts the tags back', async ({ tauriPage }) => {
    const file = path.join(fixtureDir, 'a-plain.txt')
    // A name no earlier run left in the known-tags list, or ⌘Return would have nothing to create.
    const name = `Project ${String(Date.now())}`
    await openEditorOn(tauriPage, 'a-plain.txt')
    await typeInField(tauriPage, name)
    await tauriPage.keyboard.press('Meta+Enter')
    await tauriPage.keyboard.press('Enter')

    await expect.poll(() => tagsOnDisk(file), { timeout: waitBudget(8000) }).toEqual([`${name}\n0`])
    expect(await editorIsOpen(tauriPage)).toBe(false)

    await clickButtonByText(tauriPage, '.toast-actions button', 'Undo')
    await expect.poll(() => tagsOnDisk(file), { timeout: waitBudget(8000) }).toEqual([])
  })

  test('Return on a typed name picks the existing tag, never a near-duplicate', async ({ tauriPage }) => {
    const file = path.join(fixtureDir, 'b-plain.txt')
    await openEditorOn(tauriPage, 'b-plain.txt')
    await typeInField(tauriPage, 'work')
    await tauriPage.keyboard.press('Enter') // picks "Work", the field clears
    await tauriPage.keyboard.press('Enter') // applies

    await expect.poll(() => tagsOnDisk(file), { timeout: waitBudget(8000) }).toEqual(['Work\n0'])
  })

  test('⌘R renames a tag across the folder, after counting it', async ({ tauriPage }) => {
    const file = path.join(fixtureDir, 'k-work.txt')
    await openEditorOn(tauriPage, 'k-work.txt')
    // The file's own tag is the first row, highlighted.
    await tauriPage.keyboard.press('Meta+r')
    await expect
      .poll(async () => tauriPage.evaluate<boolean>(`!!document.querySelector('[data-testid="tag-rename-name"]')`), {
        timeout: waitBudget(8000),
      })
      .toBeTruthy()
    await tauriPage.fill('[data-testid="tag-rename-name"] input, input[data-testid="tag-rename-name"]', 'Job')
    await expect
      .poll(
        async () =>
          tauriPage.evaluate<string>(`document.querySelector('[data-testid="tag-rename-count"]')?.textContent ?? ''`),
        { timeout: waitBudget(8000) },
      )
      .toContain('One item carries')
    await clickButtonByText(tauriPage, 'button', 'Rename on one item')

    await expect.poll(() => tagsOnDisk(file), { timeout: waitBudget(15000) }).toEqual(['Job\n0'])
    await waitForTransferUiToSettle(tauriPage)
  })
})
