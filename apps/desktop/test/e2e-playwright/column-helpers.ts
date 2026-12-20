/**
 * Shared steps for the file-list column specs (`column-visibility.spec.ts`, `column-tags-attributes.spec.ts`):
 * what the focused pane's header and rows show, how a column is toggled from each of its three routes, and the
 * Finder-tag and BSD-flag fixtures. Selectors only read the DOM the real app draws; nothing here stubs a backend.
 */

import fs from 'fs'
import path from 'path'
import { execFileSync } from 'child_process'
import { waitBudget } from './wait-budget.js'
import { expect } from './fixtures.js'
import { dispatchMenuCommand, emitBackendEvent, executeViaCommandPalette, getFixtureRoot } from './helpers.js'
import type { PageLike } from './helpers.js'
import { bplistOfStrings } from '../e2e-shared/about-fixtures.js'
import { mcpCall } from '../e2e-shared/mcp-client.js'

/** The four columns a person can toggle, by their wire words (`FullColumn` in `bindings.ts`). */
export type ToggleableColumn = 'tags' | 'size' | 'date' | 'attributes'

export const DEFAULT_COLUMNS: Record<ToggleableColumn, boolean> = {
  tags: false,
  size: true,
  date: true,
  attributes: false,
}

export const PANE = '.file-pane.is-focused'

const COLUMN_COMMAND: Record<ToggleableColumn, string> = {
  tags: 'view.toggleColumnTags',
  size: 'view.toggleColumnSize',
  date: 'view.toggleColumnDate',
  attributes: 'view.toggleColumnAttributes',
}

const COLUMN_PALETTE_QUERY: Record<ToggleableColumn, string> = {
  tags: 'Show or hide the Tags column',
  size: 'Show or hide the Size column',
  date: 'Show or hide the Date column',
  attributes: 'Show or hide the Attributes column',
}

/** Which of the four toggleable columns the focused pane's Full header shows right now. */
export async function shownColumns(tauriPage: PageLike): Promise<Record<ToggleableColumn, boolean>> {
  return tauriPage.evaluate<Record<ToggleableColumn, boolean>>(`(function () {
        var header = document.querySelector('${PANE} .full-list-container .header-row');
        var labels = header ? Array.prototype.map.call(header.querySelectorAll('.sortable-header .label'),
            function (el) { return el.textContent.trim(); }) : [];
        return {
            tags: labels.indexOf('Tags') >= 0,
            size: labels.indexOf('Size') >= 0,
            date: !!(header && header.querySelector('.header-date')),
            attributes: labels.indexOf('Attributes') >= 0,
        };
    })()`)
}

/** Toggles `column` the way View > Columns does (the menu emits this command). */
export async function toggleFromMenu(tauriPage: PageLike, column: ToggleableColumn): Promise<void> {
  await dispatchMenuCommand(tauriPage, COLUMN_COMMAND[column])
}

/** Toggles `column` from the command palette. */
export async function toggleFromPalette(tauriPage: PageLike, column: ToggleableColumn): Promise<void> {
  await executeViaCommandPalette(tauriPage, COLUMN_PALETTE_QUERY[column])
}

/**
 * Toggles `column` the way a pick in the header's popup does: the popup is native (or in-page on other platforms),
 * which a webview-only harness can't click, so this emits the one event the backend sends after a pick
 * (`full-columns-pick`). Nothing in Rust listens to it, so it's safe to emit (`helpers/core.ts::emitBackendEvent`).
 */
export async function toggleFromHeaderPopup(
  tauriPage: PageLike,
  column: ToggleableColumn,
  pane: 'left' | 'right' = 'left',
): Promise<void> {
  await emitBackendEvent(tauriPage, 'full-columns-pick', { pane, pick: { kind: 'toggle', column } })
}

/** Waits until the focused pane's header shows exactly `expected`. */
export async function expectShown(
  tauriPage: PageLike,
  expected: Record<ToggleableColumn, boolean>,
  label: string,
): Promise<void> {
  await expect
    .poll(async () => JSON.stringify(await shownColumns(tauriPage)), {
      message: label,
      timeout: waitBudget(5000),
    })
    .toBe(JSON.stringify(expected))
}

/** Puts the focused pane's active tab back on Size and Date only. */
export async function restoreDefaultColumns(tauriPage: PageLike): Promise<void> {
  const now = await shownColumns(tauriPage)
  for (const column of Object.keys(DEFAULT_COLUMNS) as ToggleableColumn[]) {
    if (now[column] !== DEFAULT_COLUMNS[column]) await toggleFromMenu(tauriPage, column)
  }
  await expectShown(tauriPage, DEFAULT_COLUMNS, 'columns back to the default')
}

/** The focused pane's visible rows' file names, in DOM (so list) order, `..` left out. */
export async function visibleFileNames(tauriPage: PageLike): Promise<string[]> {
  return tauriPage.evaluate<string[]>(`(function () {
        var rows = document.querySelectorAll('${PANE} .file-entry[data-filename]');
        var names = [];
        for (var i = 0; i < rows.length; i++) {
            var name = rows[i].getAttribute('data-filename');
            if (name && name !== '..') names.push(name);
        }
        return names;
    })()`)
}

/** The focused pane's active sort header: its label and whether it points up. `null` when no header is lit. */
export async function activeSortHeader(tauriPage: PageLike): Promise<{ label: string; ascending: boolean } | null> {
  return tauriPage.evaluate<{ label: string; ascending: boolean } | null>(`(function () {
        var active = document.querySelector('${PANE} .header-row .sortable-header.is-active');
        if (!active) return null;
        var label = active.querySelector('.label');
        var indicator = active.querySelector('.sort-indicator');
        return {
            label: label ? label.textContent.trim() : '',
            ascending: !!indicator && indicator.textContent.trim() === '▲',
        };
    })()`)
}

/** Clicks the focused pane's header button named `label` ("Tags", "Attributes", …), in Full or Brief. */
export async function clickSortHeader(tauriPage: PageLike, label: string): Promise<void> {
  const clicked = await tauriPage.evaluate<boolean>(`(function () {
        var buttons = document.querySelectorAll('${PANE} .header-row .sortable-header');
        for (var i = 0; i < buttons.length; i++) {
            var text = buttons[i].querySelector('.label');
            if (text && text.textContent.trim() === ${JSON.stringify(label)}) { buttons[i].click(); return true; }
        }
        return false;
    })()`)
  expect(clicked, `a "${label}" header button`).toBe(true)
}

/** The text of `column`'s cell in the row for `fileName` (`.col-tags` or `.col-attributes`), or `null` when none draws. */
export async function cellText(tauriPage: PageLike, fileName: string, column: string): Promise<string | null> {
  return tauriPage.evaluate<string | null>(`(function () {
        var row = document.querySelector('${PANE} .file-entry[data-filename=${JSON.stringify(fileName)}]');
        var cell = row ? row.querySelector('.col-${column}') : null;
        return cell ? cell.textContent.replace(/\\s+/g, ' ').trim() : null;
    })()`)
}

// ── Fixtures ────────────────────────────────────────────────────────────────

export const COLUMNS_FIXTURE_SUBDIR = 'columns-fixtures'

/** A tag as Finder stores it: its name, and a color index after a newline (0 none, 2 green, 4 blue, 6 red, …). */
export function writeFinderTags(file: string, tags: string[]): void {
  const hex = bplistOfStrings(tags).toString('hex')
  execFileSync('xattr', ['-wx', 'com.apple.metadata:_kMDItemUserTags', hex, file])
}

/** The BSD "user immutable" flag: Finder's Locked. */
export function lockFile(file: string): void {
  execFileSync('chflags', ['uchg', file])
}

/** Removes the fixture folder, unlocking first (a locked file refuses `rm`). */
export function removeColumnsFixture(): void {
  const dir = path.join(getFixtureRoot(), COLUMNS_FIXTURE_SUBDIR)
  if (!fs.existsSync(dir)) return
  if (process.platform === 'darwin') {
    try {
      execFileSync('chflags', ['-R', 'nouchg', dir])
    } catch {
      // Nothing locked, or already gone.
    }
  }
  fs.rmSync(dir, { recursive: true, force: true })
}

/**
 * The tagged folder the column specs share: three tagged files, three untagged ones, one of them Locked.
 * Tag names sort Blue < Red < Work, so a Tags sort reads blue, red, work, then the untagged.
 */
export function ensureColumnsFixture(): string {
  removeColumnsFixture()
  const dir = path.join(getFixtureRoot(), COLUMNS_FIXTURE_SUBDIR)
  fs.mkdirSync(dir, { recursive: true })
  for (const name of ['a-plain.txt', 'b-plain.txt', 'c-locked.txt', 'k-work.txt', 'm-red.txt', 'z-blue.txt']) {
    fs.writeFileSync(path.join(dir, name), 'x'.repeat(100))
  }
  if (process.platform === 'darwin') {
    writeFinderTags(path.join(dir, 'z-blue.txt'), ['Blue\n4'])
    writeFinderTags(path.join(dir, 'm-red.txt'), ['Red\n6'])
    writeFinderTags(path.join(dir, 'k-work.txt'), ['Work'])
    lockFile(path.join(dir, 'c-locked.txt'))
  }
  return dir
}

/** Opens `dir` in the left pane in `mode`, and waits for its first row to draw. */
export async function openFixtureInLeftPane(
  tauriPage: PageLike,
  dir: string,
  mode: 'full' | 'brief',
  navigate: (pane: 'left' | 'right', dir: string) => Promise<unknown>,
): Promise<void> {
  await navigate('left', dir)
  await mcpCall('set_view_mode', { pane: 'left', mode })
  await expect
    .poll(async () => (await visibleFileNames(tauriPage)).includes('a-plain.txt'), { timeout: waitBudget(8000) })
    .toBeTruthy()
}
