/**
 * E2E for Compare by content (⇧F3): the main window's entry, the compare window's text views
 * (connected and aligned), its four title-bar toggles and their persistence, the byte view for a
 * binary pair, and closing a window while its open still runs.
 *
 * The compare window is a restricted child window (`compare-<time>-<n>`), opened here only
 * through the real key on the main window and closed through `closeScopedWindow`. Its DOM
 * contract is `src/routes/compare/` (`CLAUDE.md` there): every row is a `.compare-row` holding
 * one `.cell` per side with `data-side` and `data-kind`, the connected layout draws its ribbons
 * in `[data-compare-connector]`, and the toolbar's count is `[data-compare-count]`.
 *
 * Fixtures live in this spec's own `compare-fixtures/` beside `left/` and `right/` (the leak
 * guard watches only those two), rebuilt from scratch in `beforeAll`; `afterAll` drops the big pair.
 *
 * Out of scope: an over-cap text pair (50 MB or a million lines, `TEXT_COMPARE_MAX_*` in
 * `crates/cmdr-viewer/src/compare/mod.rs`). A fixture that size costs more disk and time per run
 * than the refusal is worth here; the cap's answer is unit-tested in Rust.
 */

import { waitBudget } from './wait-budget.js'
import fs from 'fs'
import path from 'path'
import { test, expect } from './fixtures.js'
import { ensureMcpClient, mcpCall, mcpMoveCursor, mcpNavToPath } from '../e2e-shared/mcp-client.js'
import { defaultKey } from './helpers/registry-keys.js'
import {
  clickButtonByText,
  closeScopedWindow,
  ensureAppReady,
  expectAndDismissToast,
  getFixtureRoot,
  pressKey,
} from './helpers.js'
import type { TauriPage } from '@srsholmes/tauri-playwright'

const FIXTURE_SUBDIR = 'compare-fixtures'

const TEXT_LEFT = 'text-left.txt'
const TEXT_RIGHT = 'text-right.txt'
const BIN_LEFT = 'bytes-left.bin'
const BIN_RIGHT = 'bytes-right.bin'
const SLOW_LEFT = 'slow-left.txt'
const SLOW_RIGHT = 'slow-right.txt'
const SUBFOLDER = 'a-folder'

/** Where the binary pair first differs. Far enough in that the byte view has to scroll to show it. */
const BINARY_FIRST_DIFFERENCE = 40_000

/** The four options in title-bar order, with their chip labels and their keys' commands. */
const OPTIONS = [
  { label: 'Ignore whitespace', command: 'compare.toggleIgnoreWhitespace', setting: 'compare.ignoreWhitespace' },
  { label: 'Ignore line endings', command: 'compare.toggleIgnoreLineEndings', setting: 'compare.ignoreLineEndings' },
  { label: 'Show all lines', command: 'compare.toggleShowAll', setting: 'compare.showAllLines' },
  { label: 'Align changes', command: 'compare.toggleAlignChanges', setting: 'compare.alignChanges' },
] as const
type OptionLabel = (typeof OPTIONS)[number]['label']

function fixtureDir(): string {
  return path.join(getFixtureRoot(), FIXTURE_SUBDIR)
}

/**
 * The small text pair. 30 lines on the left; the right differs in four places:
 * - line 3 by whitespace only (Ignore whitespace drops it),
 * - line 6 by its line ending only, CRLF on the right (Ignore line endings drops it),
 * - line 14 by content (always a change),
 * - one line inserted after line 20 (always a change; it shifts every later right row by one).
 * The unchanged run after the insertion is longer than twice the 3 context lines, so it folds
 * unless "Show all lines" is on.
 */
function textPair(): { left: string; right: string } {
  const left: string[] = []
  const right: string[] = []
  for (let n = 1; n <= 30; n++) {
    const plain = `placeholder line ${String(n).padStart(2, '0')}`
    if (n === 3) {
      left.push('spacing  test = 1\n')
      right.push('spacing test = 1\n')
    } else if (n === 6) {
      left.push(`${plain}\n`)
      right.push(`${plain}\r\n`)
    } else if (n === 14) {
      left.push('color = red\n')
      right.push('color = blue\n')
    } else {
      left.push(`${plain}\n`)
      right.push(`${plain}\n`)
    }
    if (n === 20) right.push('extra = true\n')
  }
  return { left: left.join(''), right: right.join('') }
}

/** Two 64 KB binary files (NUL-led, so no text sniff takes them) that first differ at `BINARY_FIRST_DIFFERENCE`. */
function binaryPair(): { left: Buffer; right: Buffer } {
  const left = Buffer.alloc(64 * 1024)
  for (let i = 0; i < left.length; i++) left[i] = i % 7 === 0 ? 0 : i % 251
  const right = Buffer.from(left)
  right[BINARY_FIRST_DIFFERENCE] = (right[BINARY_FIRST_DIFFERENCE] + 1) % 256
  right[BINARY_FIRST_DIFFERENCE + 3] = (right[BINARY_FIRST_DIFFERENCE + 3] + 1) % 256
  return { left, right }
}

/**
 * A text pair big enough (about 20 MB each, under the 50 MB text cap) that opening it takes a
 * while, every 10th line changed, so the diff has real work too. Only the close-while-opening
 * test opens it.
 */
function writeSlowPair(dir: string): void {
  const leftLines: string[] = []
  const rightLines: string[] = []
  for (let n = 0; n < 400_000; n++) {
    const line = `placeholder row ${String(n).padStart(7, '0')} lorem ipsum dolor sit amet\n`
    leftLines.push(line)
    rightLines.push(n % 10 === 0 ? `changed row ${String(n).padStart(7, '0')} lorem ipsum dolor sit amet\n` : line)
  }
  fs.writeFileSync(path.join(dir, SLOW_LEFT), leftLines.join(''))
  fs.writeFileSync(path.join(dir, SLOW_RIGHT), rightLines.join(''))
}

function buildFixtures(): void {
  const dir = fixtureDir()
  fs.rmSync(dir, { recursive: true, force: true })
  fs.mkdirSync(path.join(dir, SUBFOLDER), { recursive: true })
  const text = textPair()
  fs.writeFileSync(path.join(dir, TEXT_LEFT), text.left)
  fs.writeFileSync(path.join(dir, TEXT_RIGHT), text.right)
  const bytes = binaryPair()
  fs.writeFileSync(path.join(dir, BIN_LEFT), bytes.left)
  fs.writeFileSync(path.join(dir, BIN_RIGHT), bytes.right)
  writeSlowPair(dir)
}

// ── Remembered options (settings.json) ──────────────────────────────────────

const settingsFilePath = (() => {
  const dataDir = process.env.CMDR_DATA_DIR
  if (!dataDir) throw new Error('CMDR_DATA_DIR env var is not set; this spec needs an isolated app instance')
  return path.join(dataDir, 'settings.json')
})()

function readSettings(): Record<string, unknown> | null {
  try {
    const parsed: unknown = JSON.parse(fs.readFileSync(settingsFilePath, 'utf-8'))
    return typeof parsed === 'object' && parsed !== null ? (parsed as Record<string, unknown>) : null
  } catch {
    // Absent or mid-write: nothing to read yet.
    return null
  }
}

/** A remembered option on disk: `true` only once it was written on. */
function optionOnDisk(setting: string): boolean {
  return readSettings()?.[setting] === true
}

/** Drops the four compare options from settings.json, so every test starts from the defaults (all off). */
function clearCompareSettings(): void {
  const parsed = readSettings()
  if (!parsed) return
  let changed = false
  for (const { setting } of OPTIONS) {
    if (setting in parsed) {
      delete parsed[setting]
      changed = true
    }
  }
  if (changed) fs.writeFileSync(settingsFilePath, JSON.stringify(parsed, null, 2))
}

// ── Opening and closing compare windows ─────────────────────────────────────

async function compareLabels(mainPage: TauriPage): Promise<string[]> {
  return (await mainPage.listWindows()).map((w) => w.label).filter((l) => l.startsWith('compare-'))
}

/** Presses ⇧F3 on the main window and returns the NEW compare window it opened. */
async function pressCompare(mainPage: TauriPage): Promise<{ page: TauriPage; label: string }> {
  const before = new Set(await compareLabels(mainPage))
  await pressKey(mainPage, defaultKey('file.compareByContent'))
  const page = await mainPage.waitForWindow((w) => w.label.startsWith('compare-') && !before.has(w.label), {
    timeout: waitBudget(10000),
  })
  const label = page.targetWindow
  if (!label) throw new Error('Scoped compare page has no targetWindow label')
  return { page, label }
}

/** Waits for the compare window's open to finish, its content drawn. */
async function waitForLoaded(compare: TauriPage, contentSelector: string): Promise<void> {
  await compare.waitForSelector('.compare-window[data-window-ready="loaded"]', waitBudget(15000))
  await compare.waitForSelector(contentSelector, waitBudget(10000))
}

async function closeAllCompareWindows(mainPage: TauriPage): Promise<void> {
  for (const label of await compareLabels(mainPage)) {
    await closeScopedWindow(mainPage, mainPage, label)
  }
}

/** Both panes in the fixture folder; the left one focused with nothing selected. */
async function showFixturesInBothPanes(): Promise<void> {
  await mcpNavToPath('right', fixtureDir())
  await mcpNavToPath('left', fixtureDir())
  await mcpCall('select', { pane: 'left', start: 0, count: 0 })
}

// ── Reading the text view ───────────────────────────────────────────────────

/** The toolbar's change count, as the number it prints ("No changes" is 0). */
async function changeCount(compare: TauriPage): Promise<number> {
  const text = await compare.evaluate<string>(`document.querySelector('[data-compare-count]')?.textContent ?? ''`)
  const match = /\d+/.exec(text)
  return match ? Number(match[0]) : 0
}

/** Which chips are pressed, by label. */
async function chipStates(compare: TauriPage): Promise<Record<string, boolean>> {
  return compare.evaluate<Record<string, boolean>>(`(function() {
        var out = {};
        document.querySelectorAll('[data-compare-chips] button').forEach(function(b) {
            var copy = b.cloneNode(true);
            copy.querySelectorAll('[aria-hidden="true"]').forEach(function(h) { h.remove(); });
            out[(copy.textContent || '').trim()] = b.getAttribute('aria-pressed') === 'true';
        });
        return out;
    })()`)
}

async function expectChips(compare: TauriPage, pressed: Partial<Record<OptionLabel, boolean>>): Promise<void> {
  const want = Object.fromEntries(OPTIONS.map(({ label }) => [label, pressed[label] ?? false]))
  await expect.poll(() => chipStates(compare), { timeout: waitBudget(5000) }).toEqual(want)
}

/** The changed (non-equal, non-filler) cells per side, as `kind:lineNumber`. */
async function changedCells(compare: TauriPage): Promise<{ left: string[]; right: string[] }> {
  return compare.evaluate<{ left: string[]; right: string[] }>(`(function() {
        var out = { left: [], right: [] };
        document.querySelectorAll('.cell:not(.filler):not(.fold)[data-kind]').forEach(function(c) {
            var kind = c.getAttribute('data-kind');
            if (kind === 'equal') return;
            var number = (c.querySelector('.number')?.textContent || '').trim();
            out[c.getAttribute('data-side')].push(kind + ':' + number);
        });
        return out;
    })()`)
}

interface Box {
  top: number
  bottom: number
  left: number
  right: number
}

/** The box of the `side` cell showing line `lineNumber`, or `null` while it isn't drawn. */
async function cellBox(compare: TauriPage, side: 'left' | 'right', lineNumber: number): Promise<Box | null> {
  return compare.evaluate<Box | null>(`(function() {
        var cells = document.querySelectorAll('.cell[data-side="${side}"]:not(.filler):not(.fold)');
        for (var i = 0; i < cells.length; i++) {
            var n = (cells[i].querySelector('.number')?.textContent || '').trim();
            if (n !== '${String(lineNumber)}') continue;
            var r = cells[i].getBoundingClientRect();
            return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
        }
        return null;
    })()`)
}

/** Every ribbon fill's kind and box, in the connector strip. */
async function ribbonBoxes(compare: TauriPage): Promise<{ kind: string; box: Box }[]> {
  return compare.evaluate<{ kind: string; box: Box }[]>(`(function() {
        return Array.from(document.querySelectorAll('[data-compare-connector] path.fill')).map(function(p) {
            var r = p.getBoundingClientRect();
            return { kind: p.getAttribute('data-kind'), box: { top: r.top, bottom: r.bottom, left: r.left, right: r.right } };
        });
    })()`)
}

async function connectorBox(compare: TauriPage): Promise<Box | null> {
  return compare.evaluate<Box | null>(`(function() {
        var svg = document.querySelector('[data-compare-connector]');
        if (!svg) return null;
        var r = svg.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
    })()`)
}

async function foldCount(compare: TauriPage): Promise<number> {
  return compare.evaluate<number>(`document.querySelectorAll('.cell.fold').length`)
}

/** Sub-pixel slack for comparing two boxes laid out by the same rows. */
const PX = 1.5

/** Waits for the text view's rows to arrive, then returns the opened window. */
async function openTextPair(mainPage: TauriPage): Promise<{ page: TauriPage; label: string }> {
  await showFixturesInBothPanes()
  await mcpCall('select', { pane: 'left', names: [TEXT_LEFT, TEXT_RIGHT] })
  const opened = await pressCompare(mainPage)
  await waitForLoaded(opened.page, '.compare-text-pane .cell[data-side="left"] .number')
  await expect.poll(() => cellBox(opened.page, 'left', 1), { timeout: waitBudget(5000) }).not.toBeNull()
  return opened
}

test.describe('Compare by content', () => {
  // Each test opens one or two compare windows; the slow pair's open alone can take a few seconds.
  test.describe.configure({ timeout: waitBudget(60000) })

  test.beforeAll(() => {
    buildFixtures()
  })

  // The folder itself stays (a pane may still show it, and a vanished folder raises its own
  // notice); only the 40 MB pair goes. `beforeAll` rebuilds the lot.
  test.afterAll(() => {
    fs.rmSync(path.join(fixtureDir(), SLOW_LEFT), { force: true })
    fs.rmSync(path.join(fixtureDir(), SLOW_RIGHT), { force: true })
  })

  test.beforeEach(async ({ tauriPage }) => {
    clearCompareSettings()
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
  })

  test.afterEach(async ({ tauriPage }) => {
    await closeAllCompareWindows(tauriPage as TauriPage)
    clearCompareSettings()
  })

  test('⇧F3 opens two selected files, or the cursor file in each pane, and refuses anything else', async ({
    tauriPage,
  }) => {
    const mainPage = tauriPage as TauriPage
    await showFixturesInBothPanes()

    // Two files selected in the focused pane: the pair, in listing order.
    await mcpCall('select', { pane: 'left', names: [TEXT_LEFT, TEXT_RIGHT] })
    const fromSelection = await pressCompare(mainPage)
    await waitForLoaded(fromSelection.page, '.compare-text-pane')
    expect(await cellBox(fromSelection.page, 'left', 1)).not.toBeNull()
    await closeScopedWindow(mainPage, fromSelection.page, fromSelection.label)

    // Three selected: the toast says to pick exactly two, and no window opens.
    await mcpCall('select', { pane: 'left', names: [TEXT_LEFT, TEXT_RIGHT, BIN_LEFT] })
    await pressKey(mainPage, defaultKey('file.compareByContent'))
    await expectAndDismissToast(mainPage, 'Select exactly two files to compare')
    expect(await compareLabels(mainPage)).toEqual([])

    // Nothing selected: the file under each pane's cursor, left first.
    await mcpCall('select', { pane: 'left', start: 0, count: 0 })
    await mcpMoveCursor('right', TEXT_RIGHT)
    await mcpMoveCursor('left', TEXT_LEFT)
    const fromCursors = await pressCompare(mainPage)
    await waitForLoaded(fromCursors.page, '.compare-text-pane')
    await expect.poll(() => changeCount(fromCursors.page), { timeout: waitBudget(5000) }).toBe(4)
    await closeScopedWindow(mainPage, fromCursors.page, fromCursors.label)

    // A folder under one cursor: compare works on files, and says so.
    await mcpMoveCursor('right', SUBFOLDER)
    await mcpMoveCursor('left', TEXT_LEFT)
    await pressKey(mainPage, defaultKey('file.compareByContent'))
    await expectAndDismissToast(mainPage, 'Compare by content works on two files')
    expect(await compareLabels(mainPage)).toEqual([])
  })

  test('the connected view marks each change on both sides and ties them with ribbons', async ({ tauriPage }) => {
    const mainPage = tauriPage as TauriPage
    const { page: compare } = await openTextPair(mainPage)

    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(4)
    await expectChips(compare, {})
    // Whitespace (3), line ending (6), content (14) modify a line on both sides; the inserted line
    // is right line 21, with no left row of its own.
    await expect
      .poll(() => changedCells(compare), { timeout: waitBudget(5000) })
      .toEqual({
        left: ['modified:3', 'modified:6', 'modified:14'],
        right: ['modified:3', 'modified:6', 'modified:14', 'inserted:21'],
      })
    // The connected layout marks the insertion point on the left with a line, not a row.
    expect(
      await compare.evaluate<number>(
        `document.querySelectorAll('.insertion[data-side="left"][data-kind="inserted"]').length`,
      ),
    ).toBe(1)
    // The unchanged tail past the insertion folds.
    expect(await foldCount(compare)).toBeGreaterThan(0)

    // One ribbon per change, each spanning the strip and lying over its rows.
    const strip = await connectorBox(compare)
    expect(strip).not.toBeNull()
    const ribbons = await ribbonBoxes(compare)
    expect(ribbons.map((r) => r.kind).sort()).toEqual(['inserted', 'modified', 'modified', 'modified'])
    for (const { box } of ribbons) {
      expect(box.left).toBeLessThanOrEqual((strip as Box).left + PX)
      expect(box.right).toBeGreaterThanOrEqual((strip as Box).right - PX)
    }
    const colorLeft = await cellBox(compare, 'left', 14)
    const colorRight = await cellBox(compare, 'right', 14)
    if (!colorLeft || !colorRight) throw new Error('line 14 is not drawn on both sides')
    // Above the insertion both sides run in step, so line 14 sits at one height, and its ribbon with it.
    expect(Math.abs(colorLeft.top - colorRight.top)).toBeLessThanOrEqual(PX)
    expect(
      ribbons.some(
        ({ kind, box }) =>
          kind === 'modified' &&
          Math.abs(box.top - colorLeft.top) <= PX + 1 &&
          Math.abs(box.bottom - colorLeft.bottom) <= PX + 1,
      ),
    ).toBe(true)
    // The inserted row's ribbon reaches its row on the right.
    const inserted = await cellBox(compare, 'right', 21)
    if (!inserted) throw new Error('right line 21 is not drawn')
    const insertedRibbon = ribbons.find((r) => r.kind === 'inserted')
    expect(insertedRibbon).toBeDefined()
    expect((insertedRibbon as { box: Box }).box.bottom).toBeGreaterThanOrEqual(inserted.bottom - PX - 1)

    // Past the insertion the right side runs one row behind: left 21 and right 22 are the same line.
    const left21 = await cellBox(compare, 'left', 21)
    const right22 = await cellBox(compare, 'right', 22)
    if (!left21 || !right22) throw new Error('lines past the insertion are not drawn')
    const rowHeight = left21.bottom - left21.top
    expect(right22.top - left21.top).toBeGreaterThan(rowHeight - PX)
  })

  test("each option's key and chip toggle it, and Align changes lines the rows up", async ({ tauriPage }) => {
    const mainPage = tauriPage as TauriPage
    const { page: compare } = await openTextPair(mainPage)
    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(4)

    // Ignore whitespace, by key: line 3's change goes.
    await pressKey(compare, defaultKey('compare.toggleIgnoreWhitespace'))
    await expectChips(compare, { 'Ignore whitespace': true })
    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(3)
    await expect
      .poll(async () => (await changedCells(compare)).left, { timeout: waitBudget(5000) })
      .not.toContain('modified:3')

    // Ignore line endings, by chip: line 6's change goes too.
    await clickButtonByText(compare, '[data-compare-chips] button', 'Ignore line endings')
    await expectChips(compare, { 'Ignore whitespace': true, 'Ignore line endings': true })
    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(2)
    await expect
      .poll(() => changedCells(compare), { timeout: waitBudget(5000) })
      .toEqual({ left: ['modified:14'], right: ['modified:14', 'inserted:21'] })

    // Both back off, one by chip and one by key.
    await clickButtonByText(compare, '[data-compare-chips] button', 'Ignore whitespace')
    await pressKey(compare, defaultKey('compare.toggleIgnoreLineEndings'))
    await expectChips(compare, {})
    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(4)

    // Show all lines, by key: the fold opens. And off again, by chip.
    expect(await foldCount(compare)).toBeGreaterThan(0)
    await pressKey(compare, defaultKey('compare.toggleShowAll'))
    await expectChips(compare, { 'Show all lines': true })
    await expect.poll(() => foldCount(compare), { timeout: waitBudget(5000) }).toBe(0)
    await expect.poll(() => cellBox(compare, 'left', 30), { timeout: waitBudget(5000) }).not.toBeNull()
    await clickButtonByText(compare, '[data-compare-chips] button', 'Show all lines')
    await expectChips(compare, {})
    await expect.poll(() => foldCount(compare), { timeout: waitBudget(5000) }).toBeGreaterThan(0)

    // Align changes, by key: one scroller, the inserted line faced by a filler, and every line
    // past it on the same row as its twin (left 21 beside right 22).
    await pressKey(compare, defaultKey('compare.toggleAlignChanges'))
    await expectChips(compare, { 'Align changes': true })
    await compare.waitForSelector('.compare-aligned', waitBudget(5000))
    expect(await compare.isVisible('.compare-connected')).toBe(false)
    await expect
      .poll(
        () =>
          compare.evaluate<number>(
            `document.querySelectorAll('.cell.filler[data-side="left"][data-kind="inserted"]').length`,
          ),
        {
          timeout: waitBudget(5000),
        },
      )
      .toBe(1)
    await expect.poll(() => cellBox(compare, 'right', 22), { timeout: waitBudget(5000) }).not.toBeNull()
    for (const [leftLine, rightLine] of [
      [3, 3],
      [14, 14],
      [20, 20],
      [21, 22],
      [23, 24],
    ]) {
      const l = await cellBox(compare, 'left', leftLine)
      const r = await cellBox(compare, 'right', rightLine)
      if (!l || !r) throw new Error(`aligned rows ${String(leftLine)}/${String(rightLine)} are not drawn`)
      expect(Math.abs(l.top - r.top), `left ${String(leftLine)} beside right ${String(rightLine)}`).toBeLessThanOrEqual(
        PX,
      )
    }
    const filler = await compare.evaluate<Box | null>(`(function() {
        var f = document.querySelector('.cell.filler[data-side="left"]');
        if (!f) return null;
        var r = f.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
    })()`)
    const insertedRow = await cellBox(compare, 'right', 21)
    if (!filler || !insertedRow) throw new Error('the filler or its inserted row is not drawn')
    expect(Math.abs(filler.top - insertedRow.top)).toBeLessThanOrEqual(PX)
    await expect.poll(() => changeCount(compare), { timeout: waitBudget(5000) }).toBe(4)

    // And back to the connected layout, by chip.
    await clickButtonByText(compare, '[data-compare-chips] button', 'Align changes')
    await expectChips(compare, {})
    await compare.waitForSelector('.compare-connected', waitBudget(5000))
  })

  test('the options a window was left with are the next window’s', async ({ tauriPage }) => {
    const mainPage = tauriPage as TauriPage
    const first = await openTextPair(mainPage)
    await pressKey(first.page, defaultKey('compare.toggleIgnoreWhitespace'))
    await clickButtonByText(first.page, '[data-compare-chips] button', 'Align changes')
    await expectChips(first.page, { 'Ignore whitespace': true, 'Align changes': true })
    await expect.poll(() => changeCount(first.page), { timeout: waitBudget(5000) }).toBe(3)
    // The write goes through the main window's settings save (debounced): wait for it on disk.
    await expect
      .poll(() => optionOnDisk('compare.ignoreWhitespace') && optionOnDisk('compare.alignChanges'), {
        timeout: waitBudget(5000),
      })
      .toBe(true)
    await closeScopedWindow(mainPage, first.page, first.label)

    const second = await openTextPair(mainPage)
    await expectChips(second.page, { 'Ignore whitespace': true, 'Align changes': true })
    await second.page.waitForSelector('.compare-aligned', waitBudget(5000))
    await expect.poll(() => changeCount(second.page), { timeout: waitBudget(5000) }).toBe(3)

    // Back to the defaults through the window itself, so the shared app ends where it started.
    await clickButtonByText(second.page, '[data-compare-chips] button', 'Ignore whitespace')
    await pressKey(second.page, defaultKey('compare.toggleAlignChanges'))
    await expectChips(second.page, {})
    await expect
      .poll(() => optionOnDisk('compare.ignoreWhitespace') || optionOnDisk('compare.alignChanges'), {
        timeout: waitBudget(5000),
      })
      .toBe(false)
  })

  test('a binary pair opens the byte view at the first difference', async ({ tauriPage }) => {
    const mainPage = tauriPage as TauriPage
    await showFixturesInBothPanes()
    await mcpCall('select', { pane: 'left', names: [BIN_LEFT, BIN_RIGHT] })
    const { page: compare } = await pressCompare(mainPage)
    await waitForLoaded(compare, '.compare-binary .raw-byte-view')

    expect(await compare.textContent('.compare-binary .verdict')).toContain(
      `First difference at byte ${BINARY_FIRST_DIFFERENCE.toLocaleString('en-US')}`,
    )
    // Both views have scrolled to it, and the differing bytes are marked on screen in each.
    await expect
      .poll(
        () =>
          compare.evaluate<boolean[]>(`(function() {
            return Array.from(document.querySelectorAll('.compare-binary .raw-byte-view')).map(function(view) {
                var box = view.getBoundingClientRect();
                var marked = Array.from(view.querySelectorAll('.raw-cell.differs')).some(function(cell) {
                    var r = cell.getBoundingClientRect();
                    return r.top >= box.top && r.bottom <= box.bottom;
                });
                return view.scrollTop > 0 && marked;
            });
        })()`),
        { timeout: waitBudget(5000) },
      )
      .toEqual([true, true])
  })

  test('closing a window while it opens leaves the app answering, and the next compare opens', async ({
    tauriPage,
  }) => {
    const mainPage = tauriPage as TauriPage
    await showFixturesInBothPanes()
    await mcpCall('select', { pane: 'left', names: [SLOW_LEFT, SLOW_RIGHT] })
    const slow = await pressCompare(mainPage)
    // Closed the moment it exists, while the open still reads 20 MB a side (about 350 ms on an
    // idle M-series Mac, longer under load). The read first says it really was mid-open: a
    // window that had already loaded would make this test the plain close every other one runs.
    const readyState = await slow.page.evaluate<string>(
      `document.querySelector('.compare-window')?.getAttribute('data-window-ready') ?? 'not mounted'`,
    )
    expect(readyState, 'the slow pair had already opened, so the close raced nothing').not.toBe('loaded')
    await closeScopedWindow(mainPage, slow.page, slow.label)

    // The main window still answers its keys: the panes move and a second compare opens and draws.
    await mcpCall('select', { pane: 'left', names: [TEXT_LEFT, TEXT_RIGHT] })
    const next = await pressCompare(mainPage)
    await waitForLoaded(next.page, '.compare-text-pane .cell[data-side="left"] .number')
    await expect.poll(() => changeCount(next.page), { timeout: waitBudget(5000) }).toBe(4)
    expect(await compareLabels(mainPage)).toEqual([next.label])
  })
})
