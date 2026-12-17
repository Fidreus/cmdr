/**
 * Shared primitives for the Change attributes specs (`change-attributes.spec.ts`,
 * `change-attributes-tree.spec.ts`, `change-attributes-sftp.spec.ts`): the dialog's selectors,
 * its boxes by accessible name, and a mode read that never follows a link.
 *
 * ❗ The fixture manifest compares kind, size, and content, never modes, so the global `afterEach`
 * can't see a leaked mode. Every spec sets its own starting modes on items it made or on
 * `file-a.txt` / `file-b.txt`, and puts the originals back in a `finally` after
 * `drainOperations()`. ❌ Never `bulk/`: on macOS its files are hard links into a cache every
 * shard shares.
 */

import { waitBudget } from './wait-budget.js'
import fs from 'fs'
import { expect } from './fixtures.js'
import { defaultKey } from './helpers/registry-keys.js'
import { pointerClick, pressKey, type PageLike } from './helpers.js'

export const DIALOG = '[data-dialog-id="change-attributes"]'
export const PROGRESS_DIALOG = '[data-dialog-id="transfer-progress"]'
export const OCTAL_FIELD = '#change-attributes-octal'
export const KEEP_OPEN_SETTING = 'fileOperations.keepProgressOpenWhenDone'

/** An item's own mode bits, a link's own included (never its target's). */
export function modeOf(file: string): number {
  return fs.lstatSync(file).mode & 0o7777
}

/** The modes of several items at once, for one `expect.poll` over all of them. */
export function modesOf(files: readonly string[]): number[] {
  return files.map(modeOf)
}

/** The accessible name of whatever holds focus. */
export async function focusedName(page: PageLike): Promise<string> {
  return page.evaluate<string>(`document.activeElement?.getAttribute('aria-label') ?? ''`)
}

/**
 * Opens the dialog over the focused pane's selection (or cursor row) with the command's own key,
 * and waits until the first grid box holds focus, which happens once the read lands.
 */
export async function openWithShortcut(page: PageLike): Promise<void> {
  await pressKey(page, defaultKey('file.changeAttributes'))
  await page.waitForSelector(`${DIALOG} [role="grid"]`, waitBudget(10000))
  await expect.poll(() => focusedName(page), { timeout: waitBudget(5000) }).toBe('Owner: Read')
}

/** One grid box's input, by its name (`Group: Write`). */
function boxExpr(name: string): string {
  return `document.querySelector('${DIALOG} input[aria-label="${name}"]')`
}

/** A grid box's shown state: `checked`, `unchecked`, or `indeterminate`. */
export async function boxState(page: PageLike, name: string): Promise<string | null> {
  return page.evaluate<string | null>(
    `${boxExpr(name)}?.closest('.checkbox-root')?.querySelector('.checkbox-control')?.getAttribute('data-state') ?? null`,
  )
}

/** Clicks a grid box as a pointer does, and waits for its state to move off `from`. */
export async function clickBox(page: PageLike, name: string): Promise<void> {
  const from = await boxState(page, name)
  expect(await pointerClick(page, boxExpr(name)), `the ${name} box is live`).toBe('clicked')
  await expect.poll(() => boxState(page, name), { timeout: waitBudget(3000) }).not.toBe(from)
}

/** The folder options' checkboxes, in order: "Also change what's inside", then smart execute. */
function folderOptionExpr(index: 0 | 1): string {
  return `document.querySelectorAll('${DIALOG} .folder-options input[type="checkbox"]')[${String(index)}]`
}

/**
 * Turns "Also change what's inside" on and picks which kind inside (the toggle group's first
 * option is Files, then Folders, then Both), optionally with smart execute.
 */
export async function changeInside(
  page: PageLike,
  which: 'files' | 'folders' | 'both',
  { smartExecute }: { smartExecute: boolean },
): Promise<void> {
  expect(await pointerClick(page, folderOptionExpr(0)), 'the inside box is live').toBe('clicked')
  const item = `document.querySelectorAll('${DIALOG} .folder-options .tg-item')[${String(['files', 'folders', 'both'].indexOf(which))}]`
  await expect.poll(() => pointerClick(page, item), { timeout: waitBudget(3000) }).toBe('clicked')
  await expect
    .poll(() => page.evaluate<string | null>(`${item}?.getAttribute('data-state') ?? null`), {
      timeout: waitBudget(3000),
    })
    .toBe('on')
  if (smartExecute) {
    expect(await pointerClick(page, folderOptionExpr(1)), 'the smart execute box is live').toBe('clicked')
    await expect
      .poll(
        () =>
          page.evaluate<string | null>(
            `${folderOptionExpr(1)}?.closest('.checkbox-root')?.querySelector('.checkbox-control')?.getAttribute('data-state') ?? null`,
          ),
        { timeout: waitBudget(3000) },
      )
      .toBe('checked')
  }
}

/** Presses Change with a pointer, once it's live. */
export async function pressChange(page: PageLike): Promise<void> {
  await page.waitForSelector(`${DIALOG} button[data-dialog-default]:not([disabled])`, waitBudget(3000))
  expect(await pointerClick(page, `document.querySelector('${DIALOG} button[data-dialog-default]')`)).toBe('clicked')
}

/** Whether any toast on screen says `text`. */
export async function toastSays(page: PageLike, text: string): Promise<boolean> {
  return page.evaluate<boolean>(
    `[...document.querySelectorAll('.toast')].some((t) => (t.textContent || '').includes(${JSON.stringify(text)}))`,
  )
}
