/**
 * Custom themes end to end.
 *
 * 1. A built-in paints every window: Retro blue selected, the main window and a viewer opened
 *    after it both resolve `--color-bg-primary` to the theme's blue, and Settings' Theme row
 *    names it.
 * 2. The author's loop with Settings CLOSED: a theme file in the instance's themes folder, selected;
 *    a save with a typo raises the toast with line, column, and did-you-mean while the last good
 *    colors stay painted; the fix clears it. Rust's watcher carries each save (`src-tauri/src/themes/`).
 * 3. The contrast probe on the real cascade: Retro blue lists no faint pair, and a file theme with
 *    pale muted text lists it on Settings' status line, at the key's line (`lib/theme/DETAILS.md`).
 *
 * Selection goes through MCP's `set_setting` (direct mode in E2E, so no question). The global
 * teardown (`theme-reset.ts`) puts the house look back and empties the themes folder.
 *
 * Colors are read off a probe element painted with the token, since a custom property's
 * computed value is the unresolved `color-mix()` / `var()` text.
 */

import fs from 'fs'
import path from 'path'
import type { TauriPage, BrowserPageAdapter } from '@srsholmes/tauri-playwright'
import { test, expect } from './fixtures.js'
import {
  closeScopedWindow,
  ensureAppReady,
  expectAndDismissToast,
  getFixtureRoot,
  openSettingsWindowViaProd,
  openViewerWindow,
} from './helpers.js'
import { ensureMcpClient, mcpCall } from '../e2e-shared/mcp-client.js'
import { themesFolder } from './theme-reset.js'
import { waitBudget } from './wait-budget.js'

/** Retro blue's `background` (`crates/cmdr-theme`'s `retro-blue.toml`). */
const RETRO_BLUE_BACKGROUND = 'rgb(0, 0, 170)'

/** Page-only helpers take either page; the multi-window flow (viewer, Settings) needs a `TauriPage`. */
type PageLike = TauriPage | BrowserPageAdapter

/** What `--color-bg-primary` resolves to in this window, as `rgb(…)`. */
function bgPrimary(page: PageLike): Promise<string> {
  return page.evaluate<string>(`(function () {
      var probe = document.createElement('div');
      probe.style.backgroundColor = 'var(--color-bg-primary)';
      document.body.appendChild(probe);
      var color = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return color;
  })()`)
}

/** The visible text of every toast in the main window, whitespace collapsed. */
function toastTexts(page: PageLike): Promise<string[]> {
  return page.evaluate<string[]>(`Array.prototype.map.call(document.querySelectorAll('.toast'), function (t) {
      return (t.textContent || '').replace(/\\s+/g, ' ').trim();
  })`)
}

/**
 * The contrast probe's list for `selection` (`lib/theme/theme-notes.ts`'s shared copy), or `null`
 * until the probe has published for it.
 */
function contrastNotes(page: PageLike, selection: string): Promise<unknown[] | null> {
  return page.evaluate<unknown[] | null>(`(function () {
      var stored = JSON.parse(localStorage.getItem('cmdr.themeNotes.v1') || 'null');
      if (!stored || stored.selection !== ${JSON.stringify(selection)}) return null;
      return stored.bySource.contrast || null;
  })()`)
}

async function selectTheme(page: PageLike, value: string): Promise<void> {
  await ensureMcpClient(page)
  await mcpCall('set_setting', { id: 'theme.active', value })
}

/** Writes a theme file the way most editors save: a temp sibling, then a rename over the name. */
function saveTheme(name: string, text: string): string {
  const folder = themesFolder()
  if (folder === null) throw new Error('CMDR_DATA_DIR is not set; theme specs need an isolated instance')
  fs.mkdirSync(folder, { recursive: true })
  const file = path.join(folder, name)
  const temp = path.join(folder, `.${name}.tmp`)
  fs.writeFileSync(temp, text)
  fs.renameSync(temp, file)
  return file
}

test.describe('Custom themes', () => {
  test.beforeEach(async ({ tauriPage }) => {
    await ensureAppReady(tauriPage)
  })

  test('a built-in theme paints the main window and a viewer opened after it', async ({ tauriPage }) => {
    const main = tauriPage as TauriPage
    const houseBackground = await bgPrimary(tauriPage)
    await selectTheme(tauriPage, 'retro-blue')

    await expect.poll(() => bgPrimary(tauriPage), { timeout: waitBudget(5000) }).toBe(RETRO_BLUE_BACKGROUND)
    expect(houseBackground).not.toBe(RETRO_BLUE_BACKGROUND)

    const viewer = await openViewerWindow(main, path.join(getFixtureRoot(), 'left', 'file-a.txt'))
    try {
      await expect.poll(() => bgPrimary(viewer), { timeout: waitBudget(5000) }).toBe(RETRO_BLUE_BACKGROUND)
    } finally {
      await closeScopedWindow(main, viewer, viewer.targetWindow ?? '')
    }

    // Settings' Theme row names the theme the setting holds.
    const settings = await openSettingsWindowViaProd(main)
    try {
      await expect
        .poll(
          () =>
            settings.evaluate<string>(
              `(document.querySelector('[id="setting-theme.active"] .select-trigger') || {}).textContent || ''`,
            ),
          { timeout: waitBudget(5000) },
        )
        .toContain('Retro blue')
    } finally {
      await closeScopedWindow(main, settings, 'settings')
    }
  })

  test('an author sees a broken save in a toast, and a fixed one clears it, with Settings closed', async ({
    tauriPage,
  }) => {
    const windows = await (tauriPage as TauriPage).listWindows()
    expect(windows.some((w) => w.label === 'settings')).toBe(false)

    saveTheme('e2e-ocean.toml', 'name = "E2E ocean"\nbackground = "#102030"\n')
    await selectTheme(tauriPage, 'file:e2e-ocean.toml')
    await expect.poll(() => bgPrimary(tauriPage), { timeout: waitBudget(5000) }).toBe('rgb(16, 32, 48)')

    // A typo on line 3: the toast names the spot and the key it meant; the rest still applies.
    saveTheme('e2e-ocean.toml', 'name = "E2E ocean"\nbackground = "#102030"\ntxet-muted = "#c0c0c0"\n')
    await expect
      .poll(async () => (await toastTexts(tauriPage)).some((t) => t.includes('Did you mean text-muted?')), {
        timeout: waitBudget(5000),
      })
      .toBe(true)
    const toast = (await toastTexts(tauriPage)).find((t) => t.includes('txet-muted')) ?? ''
    expect(toast).toContain('e2e-ocean.toml has a problem')
    expect(toast).toContain('Line 3, column 1: Cmdr doesn’t know txet-muted. Did you mean text-muted?')
    expect(toast).toContain('Open file')
    expect(await bgPrimary(tauriPage)).toBe('rgb(16, 32, 48)')

    // The fix: the toast goes, and the new value paints.
    saveTheme('e2e-ocean.toml', 'name = "E2E ocean"\nbackground = "#203040"\ntext-muted = "#c0c0c0"\n')
    await expect
      .poll(async () => (await toastTexts(tauriPage)).some((t) => t.includes('txet-muted')), {
        timeout: waitBudget(5000),
      })
      .toBe(false)
    await expect.poll(() => bgPrimary(tauriPage), { timeout: waitBudget(5000) }).toBe('rgb(32, 48, 64)')
  })

  test('a low-contrast theme lists its faint pair on the status line, and a built-in lists none', async ({
    tauriPage,
  }) => {
    const main = tauriPage as TauriPage
    // A built-in passes AA in CI, so the probe on the real cascade must agree: an empty list.
    await selectTheme(tauriPage, 'retro-blue')
    await expect.poll(() => contrastNotes(tauriPage, 'retro-blue'), { timeout: waitBudget(10000) }).toEqual([])

    // Sizes and dates in a pale gray on white: well under 4.5:1, set on line 3.
    saveTheme('e2e-faint.toml', 'name = "E2E faint"\nbackground = "#ffffff"\ntext-muted = "#dddddd"\n')
    await selectTheme(tauriPage, 'file:e2e-faint.toml')
    const settings = await openSettingsWindowViaProd(main)
    try {
      await expect
        .poll(
          () =>
            settings.evaluate<string>(
              `(document.querySelector('[data-testid="theme-status"]') || {}).textContent || ''`,
            ),
          { timeout: waitBudget(10000) },
        )
        .toContain('Line 3, column 1: Sizes and dates reach a contrast of 1.3:1')
    } finally {
      await closeScopedWindow(main, settings, 'settings')
    }
  })

  test('"Reload theme" says so when no theme file is selected', async ({ tauriPage }) => {
    await tauriPage.evaluate(`window.__TAURI_INTERNALS__.invoke('plugin:event|emit', {
        event: 'execute-command', payload: { commandId: 'view.reloadTheme' }
    })`)
    await expectAndDismissToast(tauriPage, 'No theme file is selected')
  })
})
