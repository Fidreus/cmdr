/**
 * What the specs that edit a server's file in "the person's own app" share (`remote-edit-sftp.spec.ts`,
 * `remote-edit-smb.spec.ts`, `remote-edit-places.spec.ts`, `mtp-remote-edit.spec.ts`): opening a file,
 * saving it, the corner item and its list, the conflict question, and stopping. The app is the spec itself: the `playwright-e2e` build records what it would hand to
 * one (`crate::open_mock`), so the working copy's path comes from `getOpenedPaths`.
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { expect } from './fixtures.js'
import {
  clearOpenedPaths,
  clickButtonByText,
  dismissAllToasts,
  ensureExplorerFocused,
  escapeOverlayUntilGone,
  getOpenedPaths,
  moveCursorToFile,
} from './helpers.js'
import { defaultKey } from './helpers/registry-keys.js'
import type { PageLike } from './server-ops-helpers.js'

/** The corner item: "Editing 1 file". */
export const CHIP = '[data-test="remote-edit-chip"]'
/** The list it opens. */
export const LIST = '[aria-label="Files being edited"]'
const CONFLICT = '[data-dialog-id="remote-edit-conflict"]'

const chipSays = (tauriPage: PageLike): Promise<string> =>
  tauriPage.evaluate<string>(`document.querySelector('${CHIP}')?.textContent.trim() ?? ''`)

export async function untilChipSays(tauriPage: PageLike, words: string): Promise<void> {
  await expect.poll(() => chipSays(tauriPage), { timeout: waitBudget(20_000) }).toBe(words)
}

/** Presses `key` on `name`, and answers with where the app got its working copy. */
export async function openIn(tauriPage: PageLike, name: string, key: string): Promise<string> {
  await clearOpenedPaths(tauriPage)
  expect(await moveCursorToFile(tauriPage, name)).toBe(true)
  await ensureExplorerFocused(tauriPage)
  await tauriPage.keyboard.press(key)
  return (await workingCopies(tauriPage, 1))[0]
}

export async function workingCopies(tauriPage: PageLike, count: number): Promise<string[]> {
  await expect.poll(async () => (await getOpenedPaths(tauriPage)).length, { timeout: waitBudget(20_000) }).toBe(count)
  return getOpenedPaths(tauriPage)
}

/** F4. */
export const edit = (tauriPage: PageLike, name: string): Promise<string> =>
  openIn(tauriPage, name, defaultKey('file.edit'))

/** Saves the way vim and most Mac apps do: a new file takes the old one's place. */
export function saveByRename(copy: string, content: string): void {
  const temp = path.join(path.dirname(copy), `4913-${path.basename(copy)}`)
  fs.writeFileSync(temp, content)
  fs.renameSync(temp, copy)
}

export async function openList(tauriPage: PageLike): Promise<void> {
  if (await tauriPage.isVisible(LIST)) return
  await tauriPage.click(CHIP)
  await expect.poll(async () => tauriPage.isVisible(LIST), { timeout: waitBudget(5000) }).toBeTruthy()
}

export async function pressInList(tauriPage: PageLike, button: string): Promise<void> {
  await openList(tauriPage)
  await clickButtonByText(tauriPage, `${LIST} button`, button, waitBudget(10_000))
}

export async function answerConflict(tauriPage: PageLike, answer: string): Promise<void> {
  await untilChipSays(tauriPage, 'Changed elsewhere')
  await pressInList(tauriPage, 'Choose what to do')
  await expect.poll(async () => tauriPage.isVisible(CONFLICT), { timeout: waitBudget(5000) }).toBeTruthy()
  await tauriPage.click(`${CONFLICT} [data-answer="${answer}"]`)
  await expect.poll(async () => tauriPage.isVisible(CONFLICT), { timeout: waitBudget(5000) }).toBeFalsy()
  await leaveList(tauriPage)
}

/** After a question that came from the list: it's back, and Escape gives the keyboard to the pane. */
export async function leaveList(tauriPage: PageLike): Promise<void> {
  await expect.poll(async () => tauriPage.isVisible(LIST), { timeout: waitBudget(5000) }).toBeTruthy()
  await escapeOverlayUntilGone(tauriPage, LIST)
  const isInExplorer = `document.querySelector('.dual-pane-explorer')?.contains(document.activeElement) ?? false`
  await expect.poll(() => tauriPage.evaluate<boolean>(isInExplorer), { timeout: waitBudget(5000) }).toBe(true)
}

/** The file the focused pane's cursor is on, and how many are selected there. */
export const cursorAndSelection = (tauriPage: PageLike): Promise<{ cursor: string | null; selected: number }> =>
  tauriPage.evaluate(`(function () {
    var pane = document.querySelector('.file-pane.is-focused');
    var cursor = pane && pane.querySelector('.file-entry.is-under-cursor');
    return {
      cursor: cursor && cursor.getAttribute('data-filename'),
      selected: pane ? pane.querySelectorAll('.file-entry.is-selected').length : 0,
    };
  })()`)

/** Stops everything that's being edited, whatever state a test left it in. */
export async function stopEditing(tauriPage: PageLike): Promise<void> {
  await tauriPage.evaluate(`(async function () {
    var invoke = window.__TAURI_INTERNALS__.invoke;
    var edits = await invoke('list_remote_edits');
    for (var edit of edits.sessions) {
      try { await invoke('stop_remote_edit', { sessionId: edit.sessionId, how: 'trashEdit' }); } catch (e) {}
    }
  })()`)
  await expect.poll(async () => tauriPage.isVisible(CHIP), { timeout: waitBudget(20_000) }).toBeFalsy()
  await dismissAllToasts(tauriPage)
}
