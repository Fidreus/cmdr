/**
 * E2E for Full view's column reordering (#2132), against the real app:
 * - dragging a header moves its column: the ghost and the landing line show mid-drag, the
 *   header and every row follow on release, and the drag doesn't sort,
 * - the new order reaches `cmdr://state`,
 * - Escape mid-drag puts everything back,
 * - on a focused header, the tab-move keys move that column one step and focus stays on it.
 *
 * The drag is synthetic pointer events: this harness has no real mouse, and the drag session
 * listens on `window` for the move and the release, so a dispatched sequence drives the same
 * code a hand does. The feel (ghost, line, dimming) is for a human to QA. Persistence and a
 * new tab inheriting the order are pinned by the unit suites
 * (`tab-operations.column-widths.test.ts` § column order); this harness has no relaunch step.
 */

import fs from 'fs'
import path from 'path'
import { waitBudget } from './wait-budget.js'
import { test, expect } from './fixtures.js'
import { ensureAppReady, ensureExplorerFocused, getFixtureRoot } from './helpers.js'
import { defaultKeyInit } from './helpers/registry-keys.js'
import { ensureMcpClient, mcpCall, mcpNavToPath, mcpReadResource } from '../e2e-shared/mcp-client.js'

type Page = Parameters<typeof ensureAppReady>[0]

const FIXTURE_SUBDIR = 'column-order-fixtures'
const PANE = '.file-pane.is-focused .full-list-container'
const HEADER = `${PANE} .header-row`
/** The default order of the columns this fixture shows (no Git: the fixture isn't a repo). */
const DEFAULT_ORDER = ['name', 'ext', 'size', 'date']

function ensureFixture(): string {
  const dir = path.join(getFixtureRoot(), FIXTURE_SUBDIR)
  fs.rmSync(dir, { recursive: true, force: true })
  fs.mkdirSync(dir, { recursive: true })
  for (let i = 0; i < 6; i++) fs.writeFileSync(path.join(dir, `file-${String(i)}.txt`), 'x'.repeat(i * 100 + 1))
  return dir
}

interface OrderState {
  /** The header cells' columns, left to right on screen. */
  header: string[]
  /** The first row's cells, left to right on screen. */
  row: string[]
  sortedBy: string
}

async function readOrder(tauriPage: Page): Promise<OrderState> {
  return tauriPage.evaluate<OrderState>(`(function () {
        var header = document.querySelector(${JSON.stringify(HEADER)});
        var cells = header ? Array.from(header.querySelectorAll('[data-column]:not(.column-resize-handle)')) : [];
        var byX = function (a, b) { return a.x - b.x; };
        var headerOrder = cells
            .filter(function (el) { return !el.parentElement || !el.parentElement.closest('[data-column]'); })
            .map(function (el) { return { c: el.getAttribute('data-column'), x: el.getBoundingClientRect().left }; })
            .sort(byX)
            .map(function (e) { return e.c; });
        var row = document.querySelector(${JSON.stringify(`${PANE} .file-entry`)});
        var rowOrder = ['name', 'ext', 'size', 'date']
            .map(function (c) {
                var el = row && row.querySelector('.col-' + c);
                return el ? { c: c, x: el.getBoundingClientRect().left } : null;
            })
            .filter(Boolean)
            .sort(byX)
            .map(function (e) { return e.c; });
        var active = header && header.querySelector('.sortable-header.is-active');
        return { header: headerOrder, row: rowOrder, sortedBy: active ? active.getAttribute('aria-label') || '' : '' };
    })()`)
}

/**
 * Presses `column`'s header and moves to `toColumn`'s left edge (2 px in), then either releases,
 * presses Escape, or stops mid-drag (`'hold'`) to look at the overlay.
 */
async function dragHeader(
  tauriPage: Page,
  column: string,
  toColumn: string,
  end: 'release' | 'escape' | 'hold',
): Promise<void> {
  await tauriPage.evaluate(`(function () {
        var header = document.querySelector(${JSON.stringify(HEADER)});
        var from = header.querySelector('[data-column="${column}"]');
        var to = header.querySelector('[data-column="${toColumn}"]');
        if (!from || !to) throw new Error('no header for ${column} or ${toColumn}');
        var grab = from.matches('.header-date') ? from.querySelector('.sortable-header') : from;
        var r = grab.getBoundingClientRect();
        var x = r.left + r.width / 2;
        var y = r.top + r.height / 2;
        var tx = to.getBoundingClientRect().left + 2;
        var base = { bubbles: true, cancelable: true, pointerId: 1, isPrimary: true, button: 0, clientY: y };
        grab.dispatchEvent(new PointerEvent('pointerdown', Object.assign({}, base, { clientX: x, buttons: 1 })));
        window.dispatchEvent(new PointerEvent('pointermove', Object.assign({}, base, { clientX: (x + tx) / 2, buttons: 1 })));
        window.dispatchEvent(new PointerEvent('pointermove', Object.assign({}, base, { clientX: tx, buttons: 1 })));
        if (${JSON.stringify(end)} === 'escape') {
            window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        }
        if (${JSON.stringify(end)} !== 'hold') {
            window.dispatchEvent(new PointerEvent('pointerup', Object.assign({}, base, { clientX: tx, buttons: 0 })));
            grab.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, clientX: tx, clientY: y }));
        }
    })()`)
}

async function releaseHeldDrag(tauriPage: Page): Promise<void> {
  await tauriPage.evaluate(`(function () {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 1, isPrimary: true, button: 0 }));
    })()`)
}

/**
 * Focuses `column`'s header and presses `commandId`'s default key on it, in ONE evaluate, so
 * nothing can move focus between the two (a user reaches the header through "Move focus to the
 * pane controls"). Resolves to the column focused right after the move settles.
 */
async function pressMoveKeyOn(
  tauriPage: Page,
  column: string,
  commandId: 'tab.moveLeft' | 'tab.moveRight',
): Promise<string> {
  const init = defaultKeyInit(commandId)
  return tauriPage.evaluate<string>(`(async function () {
        var cell = document.querySelector(${JSON.stringify(HEADER)} + ' [data-column="' + ${JSON.stringify(column)} + '"]');
        var button = cell && (cell.matches('button') ? cell : cell.querySelector('.sortable-header'));
        if (!button) throw new Error('no header button for ' + ${JSON.stringify(column)});
        button.focus();
        var init = Object.assign({ bubbles: true, cancelable: true }, ${JSON.stringify(init)});
        button.dispatchEvent(new KeyboardEvent('keydown', init));
        await new Promise(function (resolve) { setTimeout(resolve, 50); });
        var el = document.activeElement;
        var focused = el && el.closest && el.closest('[data-column]');
        return focused ? focused.getAttribute('data-column') || '' : '';
    })()`)
}

/** The left pane's tab lines in `cmdr://state`, left to right. */
async function leftTabLines(): Promise<string[]> {
  const left = (await mcpReadResource('cmdr://state')).split('\nright:')[0]
  return left.split('\n').filter((line) => /^\s*- i:\d+ id:/.test(line))
}

/**
 * The order belongs to the tab, and moving shown columns can't put the hidden ones back exactly,
 * so a test never undoes its moves: it works on one tab while an untouched copy (a new tab starts
 * from the active tab's columns) waits beside it, and afterward the copy becomes the pane's only
 * tab. Returns the copy's id.
 */
async function keepPristineCopy(): Promise<string> {
  await mcpCall('tab', { pane: 'left', action: 'close_others' }).catch(() => {})
  await mcpCall('tab', { pane: 'left', action: 'new' })
  let pristine = ''
  await expect
    .poll(
      async () => {
        const lines = await leftTabLines()
        const inactive = lines.find((line) => !line.includes('[active]'))
        pristine = inactive?.match(/id:(\S+)/)?.[1] ?? ''
        return lines.length === 2 && pristine !== ''
      },
      { timeout: waitBudget(5000) },
    )
    .toBeTruthy()
  return pristine
}

async function returnToPristineCopy(pristine: string): Promise<void> {
  if (pristine === '') return
  await mcpCall('tab', { pane: 'left', action: 'activate', tabId: pristine })
  await mcpCall('tab', { pane: 'left', action: 'close_others' })
}

test.describe('Full view column reordering', () => {
  let pristineTab = ''

  test.beforeAll(() => {
    ensureFixture()
  })

  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
    await ensureMcpClient(tauriPage)
    await mcpNavToPath('left', path.join(getFixtureRoot(), FIXTURE_SUBDIR))
    await mcpCall('set_view_mode', { pane: 'left', mode: 'full' })
    await expect
      .poll(
        async () =>
          tauriPage.evaluate<boolean>(`!!document.querySelector('.file-pane.is-focused [data-filename="file-0.txt"]')`),
        { timeout: waitBudget(5000) },
      )
      .toBeTruthy()
    pristineTab = await keepPristineCopy()
    await expect
      .poll(async () => (await readOrder(tauriPage)).header, { timeout: waitBudget(5000) })
      .toEqual(DEFAULT_ORDER)
  })

  test.afterEach(async ({ tauriPage }) => {
    await releaseHeldDrag(tauriPage).catch(() => {})
    await returnToPristineCopy(pristineTab).catch(() => {})
    pristineTab = ''
    await ensureExplorerFocused(tauriPage).catch(() => {})
  })

  test('dragging a header moves its column, header and rows alike, without sorting', async ({ tauriPage }) => {
    const before = await readOrder(tauriPage)
    expect(before.row).toEqual(DEFAULT_ORDER)

    await dragHeader(tauriPage, 'date', 'ext', 'hold')
    // Mid-drag: the see-through ghost and the accent landing line, and nothing moved yet.
    const overlay = await tauriPage.evaluate<{ ghost: boolean; line: boolean }>(`({
        ghost: !!document.querySelector('.reorder-drag-layer .ghost'),
        line: !!document.querySelector('.reorder-drag-layer .drop-line'),
    })`)
    expect(overlay).toEqual({ ghost: true, line: true })
    expect((await readOrder(tauriPage)).header).toEqual(DEFAULT_ORDER)
    await releaseHeldDrag(tauriPage)

    await dragHeader(tauriPage, 'date', 'ext', 'release')

    await expect
      .poll(async () => (await readOrder(tauriPage)).header, { timeout: waitBudget(5000) })
      .toEqual(['name', 'date', 'ext', 'size'])
    // The rows follow once the 300 ms track transition settles.
    await expect
      .poll(async () => (await readOrder(tauriPage)).row, { timeout: waitBudget(5000) })
      .toEqual(['name', 'date', 'ext', 'size'])
    expect((await readOrder(tauriPage)).sortedBy).toBe(before.sortedBy)
    // The tab's order reaches `cmdr://state` (hidden columns keep their place).
    await expect
      .poll(async () => mcpReadResource('cmdr://state'), { timeout: waitBudget(5000) })
      .toContain('[columns: size date; order: git date ext tags size attributes]')
    expect(await tauriPage.evaluate<boolean>(`!!document.querySelector('.reorder-drag-layer')`)).toBe(false)
  })

  test('Escape mid-drag puts everything back', async ({ tauriPage }) => {
    const before = await readOrder(tauriPage)
    await dragHeader(tauriPage, 'size', 'ext', 'escape')
    expect(await readOrder(tauriPage)).toEqual(before)
  })

  test('the tab-move keys move the focused header one step, and focus stays on it', async ({ tauriPage }) => {
    const focused = await pressMoveKeyOn(tauriPage, 'size', 'tab.moveLeft')

    await expect
      .poll(async () => (await readOrder(tauriPage)).header, { timeout: waitBudget(5000) })
      .toEqual(['name', 'size', 'ext', 'date'])
    expect(focused).toBe('size')

    await pressMoveKeyOn(tauriPage, 'size', 'tab.moveRight')
    await expect
      .poll(async () => (await readOrder(tauriPage)).header, { timeout: waitBudget(5000) })
      .toEqual(DEFAULT_ORDER)
  })
})
